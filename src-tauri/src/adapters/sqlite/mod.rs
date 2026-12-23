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

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::Duration;

use rusqlite::config::DbConfig;
use rusqlite::{Connection, Transaction, TransactionBehavior};
use tokio::sync::oneshot;

pub use catalog::{
    FoundRepository, FoundWorktree, HeldWorktree, NewProject, ProjectEdit, Registration,
    RepositoryOutcome,
};
pub use materials::{FoundMaterial, LinkSeen, ReviewDecision};
pub use relocate::{MovedMaterial, Relocation};
pub use tasks::{NewRun, TaskEdit};

use crate::domain::scan::{Generation, Reading};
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
    TooNew { found: i64, supported: usize },
    #[error(
        "数据文件的格式编号 {0} 无法识别，文件没有改动。请换回升级前的备份，或先把它移走再打开。"
    )]
    UnknownFormat(i64),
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
    #[error(
        "这里现在是另一个项目的工作树，要和那个项目合并。但是{0}在两边的决定不同，只能留下一个。\
         请先对其中一边撤销确认或恢复建议，再重新确认。"
    )]
    Contradiction(String),
    #[error("还有任务在运行。请先停止它。")]
    Running,
    #[error("读取期间收回了 Git 查询许可，这次的结果没有写入。")]
    NotAllowed,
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
            StoreError::Conflict(_) | StoreError::Contradiction(_) => ErrorCode::InvalidInput,
            StoreError::Running => ErrorCode::RunActive,
            StoreError::NotAllowed => ErrorCode::GitNotAllowed,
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
        let left_over = write_ahead_log(file).exists();
        let mut connection = Connection::open(file)?;
        connection.busy_timeout(Duration::from_secs(2))?;
        // 日志模式会写进文件，所以先认出版本，再改动任何设置。
        if let Err(error) = migrate::check(&connection) {
            if left_over {
                // 别的版本留下的日志原样还给它，关闭时不并入数据文件。
                connection.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)?;
            }
            return Err(error);
        }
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

/// 磁盘与仓库读取结果的唯一写入口。
///
/// 先后顺序的检查和写入在同一个事务里完成，迟到的旧结果既不会覆盖、也不会清理新结果。
/// `generation` 让同一工作区的旧一轮扫描整体作废，`reading` 决定同一对象的两次读取以谁为准。
pub struct ScanWriter<'a> {
    store: &'a ProjectStore,
    generation: Generation,
    reading: Reading,
}

impl ProjectStore {
    pub fn scan_writer(&self, generation: &Generation, reading: &Reading) -> ScanWriter<'_> {
        ScanWriter {
            store: self,
            generation: generation.clone(),
            reading: reading.clone(),
        }
    }
}

impl ScanWriter<'_> {
    async fn write<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Transaction<'_>, &Reading) -> StoreResult<T> + Send + 'static,
    ) -> StoreResult<T> {
        let (generation, reading) = (self.generation.clone(), self.reading.clone());
        self.store
            .write(move |tx| {
                if !generation.is_current() {
                    return Err(StoreError::Superseded);
                }
                work(tx, &reading)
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

/// SQLite 放在数据文件旁边的预写日志。正常关闭后不会留下。
fn write_ahead_log(file: &Path) -> PathBuf {
    let mut name = file.as_os_str().to_owned();
    name.push("-wal");
    PathBuf::from(name)
}

fn configure(connection: &Connection) -> StoreResult<()> {
    connection.pragma_update(None, "journal_mode", "WAL")?;
    connection.pragma_update(None, "synchronous", "NORMAL")?;
    connection.pragma_update(None, "foreign_keys", true)?;
    let enabled: bool = connection.pragma_query_value(None, "foreign_keys", |row| row.get(0))?;
    if !enabled {
        return Err(StoreError::Corrupt("外键约束未能启用"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 写好内容并关闭的数据文件，格式编号由调用者指定。
    fn closed_file(dir: &Path, version: i64, journal: &str) -> PathBuf {
        let file = dir.join(FILE_NAME);
        let connection = Connection::open(&file).unwrap();
        connection
            .pragma_update(None, "journal_mode", journal)
            .unwrap();
        connection
            .execute_batch("CREATE TABLE notes (text); INSERT INTO notes VALUES ('保留');")
            .unwrap();
        connection
            .pragma_update(None, "user_version", version)
            .unwrap();
        connection.close().unwrap();
        file
    }

    /// 目录里每个文件的名称和内容。
    fn contents(dir: &Path) -> Vec<(String, Vec<u8>)> {
        let mut files: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| {
                let entry = entry.unwrap();
                let name = entry.file_name().into_string().unwrap();
                (name, std::fs::read(entry.path()).unwrap())
            })
            .collect();
        files.sort();
        files
    }

    #[test]
    fn files_with_an_unknown_version_are_left_exactly_as_they_were() {
        for journal in ["DELETE", "WAL"] {
            for version in [99, 5, -1, -7] {
                let dir = tempfile::tempdir().unwrap();
                let file = closed_file(dir.path(), version, journal);
                let before = contents(dir.path());
                let refused = ProjectStore::open(&file).err().unwrap();
                match refused {
                    StoreError::TooNew { found, supported } => {
                        assert_eq!((found, supported), (version, 4));
                    }
                    StoreError::UnknownFormat(found) => {
                        assert_eq!((found, found < 0), (version, true))
                    }
                    other => panic!("{journal} {version}: {other}"),
                }
                // 日志模式也写在文件里，内容一致就说明它没有变。
                assert!(contents(dir.path()) == before, "{journal} {version}");
            }
        }
    }

    #[test]
    fn a_write_ahead_log_left_by_another_version_is_not_merged() {
        // 没有正常退出的程序会留下日志。复制它打开期间的文件，得到同样的状态。
        let live = tempfile::tempdir().unwrap();
        let connection = Connection::open(live.path().join(FILE_NAME)).unwrap();
        connection
            .pragma_update(None, "journal_mode", "WAL")
            .unwrap();
        connection
            .execute_batch(
                "CREATE TABLE notes (text); INSERT INTO notes VALUES ('还在日志里');
                 PRAGMA user_version = 99;",
            )
            .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let log = format!("{FILE_NAME}-wal");
        for name in [FILE_NAME, &log] {
            std::fs::copy(live.path().join(name), dir.path().join(name)).unwrap();
        }
        drop(connection);

        let file = dir.path().join(FILE_NAME);
        let before = contents(dir.path());
        assert!(!before[1].1.is_empty());
        let refused = ProjectStore::open(&file).err().unwrap();
        assert!(
            matches!(refused, StoreError::TooNew { found: 99, .. }),
            "{refused}"
        );
        // 读取日志要用到共享内存文件，它可以重建，不算数据。
        let mut after = contents(dir.path());
        after.retain(|(name, _)| !name.ends_with("-shm"));
        assert!(after == before);

        // 换回原来的版本打开，内容还在。
        let again = Connection::open(&file).unwrap();
        let text: String = again
            .query_row("SELECT text FROM notes", [], |row| row.get(0))
            .unwrap();
        assert_eq!(text, "还在日志里");
    }

    #[test]
    fn known_files_get_the_settings_they_need() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(FILE_NAME);
        drop(ProjectStore::open(&file).unwrap());
        let connection = Connection::open(&file).unwrap();
        let mode: String = connection
            .pragma_query_value(None, "journal_mode", |row| row.get(0))
            .unwrap();
        assert_eq!(mode, "wal");
        // 再次打开不需要升级，也就不再备份。
        drop(connection);
        drop(ProjectStore::open(&file).unwrap());
        let names: Vec<_> = contents(dir.path())
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        assert_eq!(names, [FILE_NAME]);
    }
}
