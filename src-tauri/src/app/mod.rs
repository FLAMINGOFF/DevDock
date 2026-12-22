//! 用例层。界面与命令行都只能通过 [`App`] 访问本机。
//!
//! 每个用例自己复核对象归属、目录边界和许可，不信任调用方传来的状态。扫描代数、扫描报告等
//! 临时信息只放在内存里。

mod access;
mod compare;
mod material;
mod repository;
mod scan;

use std::collections::HashMap;
use std::path::{Component, Path};
use std::sync::{Arc, Mutex};

pub use access::AccessOutcome;
pub use compare::{LocalChanges, LocalFile, LocalSummary};
pub use scan::{
    Completeness, MissingItem, MissingKind, ScanEvent, ScanReport, ScanSink, ScannedFolder,
    ScannedProject,
};

use crate::adapters::clock::Clock;
use crate::adapters::fs;
use crate::adapters::fs::discover::{Limits, describe};
use crate::adapters::git::GitReader;
use crate::adapters::sqlite::{NewProject, ProjectStore};
use crate::domain::catalog::{MaterialLink, Project, Root, Worktree};
use crate::domain::ids::{ProjectId, RootId};
use crate::error::{AppError, AppResult};

pub struct App {
    store: ProjectStore,
    git: Arc<dyn GitReader>,
    clock: Arc<dyn Clock>,
    limits: Limits,
    scans: scan::Registry,
    session: Mutex<Session>,
}

/// 只在本次运行期间有效的信息，不入库。
#[derive(Default)]
struct Session {
    reports: HashMap<RootId, ScanReport>,
    /// Git 登记了、但位于所有工作区之外的工作树。只提示位置，不访问。
    outside: HashMap<ProjectId, Vec<String>>,
}

impl App {
    pub fn new(store: ProjectStore, git: Arc<dyn GitReader>, clock: Arc<dyn Clock>) -> Self {
        Self {
            store,
            git,
            clock,
            limits: Limits::default(),
            scans: scan::Registry::default(),
            session: Mutex::default(),
        }
    }

    pub async fn roots(&self) -> AppResult<Vec<Root>> {
        Ok(self.store.roots().await?)
    }

    /// 登记用户在系统对话框中选定的目录。
    pub async fn add_root(&self, dir: &Path) -> AppResult<Root> {
        let picked = dir.to_path_buf();
        let key = blocking(move || fs::locate(&picked)).await?;
        let display = dir.to_string_lossy();
        Ok(self.store.add_root(&key, &display).await?)
    }

    /// 手工登记工作区内的一个普通目录。已移除的项目会重新出现在列表里。
    pub async fn register_folder(&self, root: &RootId, rel: &str) -> AppResult<Project> {
        let root = self.store.root(root).await?;
        let plain = Path::new(rel)
            .components()
            .all(|part| matches!(part, Component::Normal(_)));
        if rel.is_empty() || !plain {
            return Err(AppError::invalid("请选择工作区内的目录。"));
        }
        let (base, limits) = (root.key.clone(), self.limits.clone());
        let key = rel
            .split('/')
            .fold(root.key.clone(), |key, name| key.child(name));
        let target = key.clone();
        let markers = blocking(move || {
            fs::verify(&base, &target)?;
            Ok::<_, AppError>(describe(&target, &limits)?)
        })
        .await?;
        let project = NewProject {
            display_path: repository::display_under(&root, &key),
            key,
            markers,
        };
        Ok(self.store.register_project(&root.id, project).await?)
    }

    pub async fn projects(&self) -> AppResult<Vec<Project>> {
        Ok(self.store.projects().await?)
    }

    pub async fn project(&self, id: &ProjectId) -> AppResult<Project> {
        Ok(self.store.project(id).await?)
    }

    pub async fn worktrees(&self, project: &ProjectId) -> AppResult<Vec<Worktree>> {
        Ok(self.store.worktrees(project).await?)
    }

    pub async fn materials(&self, project: &ProjectId) -> AppResult<Vec<MaterialLink>> {
        Ok(self.store.links(project).await?)
    }

    /// 位于工作区之外的工作树。只有核实过仓库之后才知道。
    pub fn worktrees_outside(&self, project: &ProjectId) -> Vec<String> {
        let session = self.session.lock().unwrap();
        session.outside.get(project).cloned().unwrap_or_default()
    }
}

/// 在阻塞线程池中访问磁盘，避免慢盘拖住其他查询。
async fn blocking<T, E>(work: impl FnOnce() -> Result<T, E> + Send + 'static) -> AppResult<T>
where
    T: Send + 'static,
    E: Into<AppError> + Send + 'static,
{
    match tokio::task::spawn_blocking(work).await {
        Ok(result) => result.map_err(Into::into),
        Err(error) => std::panic::resume_unwind(error.into_panic()),
    }
}
