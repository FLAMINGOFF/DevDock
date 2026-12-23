//! 已打开的两份数据：真实工作区和样例。
//!
//! 两者各有自己的数据文件、工作区和后台任务，命令必须说明用哪一份，因此不会互相影响。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use devdock_core::adapters::clock::SystemClock;
use devdock_core::adapters::git::{GitCli, GitReader};
use devdock_core::adapters::sqlite::{FILE_NAME, ProjectStore};
use devdock_core::app::{RunView, git_program};
use devdock_core::{App, AppError, AppResult, ErrorCode, sample};
use futures_util::future::join_all;
use serde::Deserialize;
use tokio::sync::Mutex;
use tokio::task::{JoinHandle, spawn_blocking};

/// 样例全部写完后才创建。没有它就说明上次生成中断过。
const READY: &str = "ready";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Space {
    Local,
    Sample,
}

pub struct Desk {
    data: PathBuf,
    open: Mutex<HashMap<Space, Opened>>,
}

struct Opened {
    app: Arc<App>,
    /// 跟随文件变化的后台任务，以及当前页面的变化订阅。
    follower: Option<JoinHandle<()>>,
    feed: Option<JoinHandle<()>>,
}

impl Opened {
    /// 停止全部任务和后台工作，并等待数据文件关闭。
    async fn close(self) {
        self.app.stop_all_runs().await;
        for task in [self.follower, self.feed].into_iter().flatten() {
            task.abort();
            let _ = task.await;
        }
        let mut app = self.app;
        // 正在处理的命令可能还持有引用，稍等它们结束。
        for _ in 0..100 {
            match Arc::try_unwrap(app) {
                Ok(app) => {
                    let _ = spawn_blocking(move || drop(app)).await;
                    return;
                }
                Err(shared) => app = shared,
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}

impl Desk {
    pub fn new(data: PathBuf) -> Self {
        Self {
            data,
            open: Mutex::default(),
        }
    }

    pub fn data(&self) -> &Path {
        &self.data
    }

    fn sample_dir(&self) -> PathBuf {
        self.data.join("sample")
    }

    /// 首次使用时打开数据文件。打开失败会返回原因，下次调用再试。
    pub async fn app(&self, space: Space) -> AppResult<Arc<App>> {
        let mut open = self.open.lock().await;
        if let Some(opened) = open.get(&space) {
            return Ok(Arc::clone(&opened.app));
        }
        let app = match space {
            Space::Local => open_app(self.data.clone(), None).await?,
            Space::Sample => {
                if !self.sample_dir().join(READY).is_file() {
                    return Err(AppError::new(ErrorCode::NotFound, "样例还没有生成。"));
                }
                open_app(self.sample_dir(), Some(self.git(&open))).await?
            }
        };
        Ok(insert(&mut open, space, app))
    }

    /// 样例与真实工作区使用同一个 Git。
    fn git(&self, open: &HashMap<Space, Opened>) -> Arc<dyn GitReader> {
        open.get(&Space::Local).map_or_else(
            || Arc::new(GitCli::detect()) as _,
            |opened| opened.app.git(),
        )
    }

    /// 打开样例，还没有时现场生成。`fresh` 表示丢弃现有样例重新生成。
    pub async fn open_sample(&self, fresh: bool) -> AppResult<()> {
        let mut open = self.open.lock().await;
        let dir = self.sample_dir();
        if !fresh && (open.contains_key(&Space::Sample) || dir.join(READY).is_file()) {
            return Ok(());
        }
        if let Some(opened) = open.get(&Space::Sample)
            && !opened.app.running().is_empty()
        {
            return Err(AppError::new(
                ErrorCode::RunActive,
                "样例里还有任务在运行，请先停止。",
            ));
        }
        if let Some(opened) = open.remove(&Space::Sample) {
            opened.close().await;
        }
        let git = self.git(&open);
        let program = git.program().map(Path::to_path_buf).ok_or_else(|| {
            AppError::new(
                ErrorCode::GitMissing,
                "生成样例需要系统 Git。请先安装 Git，或在设置中指定位置。",
            )
        })?;
        let workspace = dir.join("workspace");
        let target = (dir.clone(), workspace.clone());
        spawn_blocking(move || {
            let (dir, workspace) = target;
            sample::clear(&dir)?;
            let service = sample::service_program();
            sample::generate(&program, service.as_deref(), &workspace)
        })
        .await
        .map_err(|error| AppError::new(ErrorCode::Internal, error.to_string()))??;
        let app = open_app(dir.clone(), Some(git)).await?;
        sample::register(&app, &workspace).await?;
        std::fs::write(dir.join(READY), "")?;
        insert(&mut open, Space::Sample, app);
        Ok(())
    }

    /// 换用另一个 Git，两份数据同时生效。
    pub async fn use_git(&self, custom: Option<PathBuf>) -> AppResult<()> {
        let app = self.app(Space::Local).await?;
        let git = reader(custom.clone());
        app.use_git(custom.as_deref(), Arc::clone(&git)).await?;
        if let Some(sample) = self.open.lock().await.get(&Space::Sample) {
            sample.app.replace_git(git);
        }
        Ok(())
    }

    /// 页面显示出上次的记录之后才来订阅，重新载入后会再次订阅，此时换掉上一个。
    ///
    /// 从第一次订阅起跟随文件变化。更早开始的话，扫描会和窗口的启动争用磁盘。
    pub async fn follow(&self, space: Space, feed: JoinHandle<()>) {
        let mut open = self.open.lock().await;
        let Some(Opened {
            app,
            follower,
            feed: current,
        }) = open.get_mut(&space)
        else {
            return feed.abort();
        };
        follower.get_or_insert_with(|| tokio::spawn(Arc::clone(app).follow_changes()));
        if let Some(previous) = current.replace(feed) {
            previous.abort();
        }
    }

    /// 两份数据里正在进行的全部运行。
    pub async fn running(&self) -> Vec<RunView> {
        let open = self.open.lock().await;
        open.values()
            .flat_map(|opened| opened.app.running())
            .collect()
    }

    pub async fn close(&self) {
        let mut open = self.open.lock().await;
        join_all(open.drain().map(|(_, opened)| opened.close())).await;
    }
}

fn insert(open: &mut HashMap<Space, Opened>, space: Space, app: App) -> Arc<App> {
    let app = Arc::new(app);
    let opened = Opened {
        app: Arc::clone(&app),
        follower: None,
        feed: None,
    };
    open.insert(space, opened);
    app
}

async fn open_app(dir: PathBuf, git: Option<Arc<dyn GitReader>>) -> AppResult<App> {
    let store = spawn_blocking(move || {
        std::fs::create_dir_all(&dir)?;
        Ok::<_, AppError>(ProjectStore::open(&dir.join(FILE_NAME))?)
    })
    .await
    .map_err(|error| AppError::new(ErrorCode::Internal, error.to_string()))??;
    let git = match git {
        Some(git) => git,
        None => reader(git_program(&store).await?),
    };
    let app = App::new(store, git, Arc::new(SystemClock));
    app.close_interrupted_runs().await?;
    Ok(app)
}

fn reader(custom: Option<PathBuf>) -> Arc<dyn GitReader> {
    Arc::new(match custom {
        Some(program) => GitCli::at(program),
        None => GitCli::detect(),
    })
}
