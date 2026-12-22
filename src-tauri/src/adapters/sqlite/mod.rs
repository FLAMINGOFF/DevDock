//! SQLite 存储。
//!
//! 所有读写排队进入同一个线程，每次操作是一个短事务。闭包里拿不到异步能力，因此事务不可能
//! 跨越 Git 查询或等待进程。业务层只见到语义方法，SQL 不离开本模块。

mod bookmarks;
mod catalog;
mod materials;
mod migrate;
mod relocate;
mod settings;
mod tasks;

use std::path::Path;
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::Duration;

use rusqlite::{Connection, Transaction, TransactionBehavior};
use tokio::sync::oneshot;

pub use catalog::{
    FoundRepository, FoundWorktree, HeldWorktree, NewProject, ProjectEdit, Registration, Rehome,
    RepositoryOutcome,
};
pub use materials::{FoundMaterial, LinkSeen, ReviewDecision};
pub use relocate::Relocation;
pub use tasks::{NewRun, TaskEdit};

use crate::domain::scan::Generation;
use crate::error::{AppError, ErrorCode};

/// 数据目录中数据文件的名称。
pub const FILE_NAME: &str = "devdock.sqlite3";

pub type StoreResult<T> = Result<T, StoreError>;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("本地数据读写失败：{0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error(
        "数据文件由更新版本的 DevDock 创建（格式 {found}，当前最高支持 {supported}）。请升级后再打开。"
    )]
    TooNew { found: i64, supported: i64 },
    #[error("升级前备份数据失败：{0}")]
    Backup(std::io::Error),
    #[error("数据中有无法识别的内容：{0}")]
    Corrupt(&'static str),
    #[error("内容已经变化，请刷新后重试。")]
    Stale,
    #[error("找不到{0}，可能已被移除。请刷新后重试。")]
    NotFound(&'static str),
    #[error("这个目录对应的仓库和之前登记的不同。重新许可 Git 查询后会改为当前仓库。")]
    RepositoryChanged,
    #[error("{0}")]
    Conflict(&'static str),
    #[error("还有任务在运行。请先停止它。")]
    Running,
    /// 已有更新的一轮扫描，本次结果作废。
    #[error("已开始新的扫描，本次结果不再写入。")]
    Superseded,
    #[error("本地数据服务已停止。")]
    Closed,
}

impl From<StoreError> for AppError {
    fn from(error: StoreError) -> Self {
        let code = match &error {
            StoreError::Stale => ErrorCode::Stale,
            StoreError::NotFound(_) => ErrorCode::NotFound,
            StoreError::RepositoryChanged => ErrorCode::RepoChanged,
            StoreError::Conflict(_) => ErrorCode::InvalidInput,
            StoreError::Running => ErrorCode::RunActive,
            StoreError::Superseded => ErrorCode::Cancelled,
            _ => ErrorCode::StoreFailed,
        };
        AppError::new(code, error.to_string())
    }
}

type Job = Box<dyn FnOnce(&mut Connection) + Send>;

pub struct ProjectStore {
    jobs: Option<mpsc::Sender<Job>>,
    worker: Option<JoinHandle<()>>,
}

impl ProjectStore {
    pub fn open(file: &Path) -> StoreResult<Self> {
        let mut connection = Connection::open(file)?;
        configure(&connection)?;
        migrate::run(&mut connection, Some(file))?;
        Ok(Self::start(connection))
    }

    fn start(mut connection: Connection) -> Self {
        let (jobs, queue) = mpsc::channel::<Job>();
        let worker = std::thread::spawn(move || {
            for job in queue {
                job(&mut connection);
            }
        });
        Self {
            jobs: Some(jobs),
            worker: Some(worker),
        }
    }

    async fn read<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Transaction<'_>) -> StoreResult<T> + Send + 'static,
    ) -> StoreResult<T> {
        self.transact(TransactionBehavior::Deferred, work).await
    }

    async fn write<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Transaction<'_>) -> StoreResult<T> + Send + 'static,
    ) -> StoreResult<T> {
        self.transact(TransactionBehavior::Immediate, work).await
    }

    async fn transact<T: Send + 'static>(
        &self,
        behavior: TransactionBehavior,
        work: impl FnOnce(&Transaction<'_>) -> StoreResult<T> + Send + 'static,
    ) -> StoreResult<T> {
        let (reply, result) = oneshot::channel();
        let job: Job = Box::new(move |connection| {
            let outcome = connection
                .transaction_with_behavior(behavior)
                .map_err(StoreError::from)
                .and_then(|transaction| {
                    // 出错时事务随之丢弃并回滚。
                    let value = work(&transaction)?;
                    transaction.commit()?;
                    Ok(value)
                });
            let _ = reply.send(outcome);
        });
        self.jobs
            .as_ref()
            .ok_or(StoreError::Closed)?
            .send(job)
            .map_err(|_| StoreError::Closed)?;
        result.await.map_err(|_| StoreError::Closed)?
    }
}

/// 扫描结果的唯一写入口。代数检查和写入在同一个事务里完成，迟到的旧结果不会覆盖新结果。
pub struct ScanWriter<'a> {
    store: &'a ProjectStore,
    generation: Generation,
}

impl ProjectStore {
    pub fn scan_writer(&self, generation: Generation) -> ScanWriter<'_> {
        ScanWriter {
            store: self,
            generation,
        }
    }
}

impl ScanWriter<'_> {
    async fn write<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Transaction<'_>) -> StoreResult<T> + Send + 'static,
    ) -> StoreResult<T> {
        let generation = self.generation.clone();
        self.store
            .write(move |tx| {
                if !generation.is_current() {
                    return Err(StoreError::Superseded);
                }
                work(tx)
            })
            .await
    }
}

impl Drop for ProjectStore {
    /// 等待已排队的写入完成再关闭文件。
    fn drop(&mut self) {
        self.jobs.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn configure(connection: &Connection) -> StoreResult<()> {
    connection.busy_timeout(Duration::from_secs(2))?;
    connection.pragma_update(None, "journal_mode", "WAL")?;
    connection.pragma_update(None, "synchronous", "NORMAL")?;
    connection.pragma_update(None, "foreign_keys", true)?;
    let enabled: bool = connection.pragma_query_value(None, "foreign_keys", |row| row.get(0))?;
    if !enabled {
        return Err(StoreError::Corrupt("外键约束未能启用"));
    }
    Ok(())
}
