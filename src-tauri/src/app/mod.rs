//! 用例层。界面与命令行都只能通过 [`App`] 访问本机。
//!
//! 每个用例自己复核对象归属、目录边界和许可，不信任调用方传来的状态。扫描代数、扫描报告等
//! 临时信息只放在内存里。

mod access;
mod bookmark;
mod compare;
mod folders;
mod launch;
mod material;
mod open;
mod overview;
mod project;
mod relocate;
mod repository;
mod roots;
mod run;
mod scan;
mod search;
mod settings;
mod task;
mod updates;
mod watch;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};

pub use access::AccessOutcome;
pub use bookmark::{
    BookmarkDraft, DirectoryCheck, MaterialCheck, ResumePlan, TaskCheck, VersionCheck,
};
pub use compare::{
    Comparison, DiffTotals, LocalChange, LocalChanges, LocalFile, LocalSummary, Revision,
    RevisionMatches,
};
pub use launch::{Blocker, Occupant, PortPlan, ProgramFile, RunPreview};
pub use material::MaterialDetail;
pub use open::OpenTarget;
pub use overview::{BookmarkView, Overview, ProjectCard, RootView};
pub use project::{MaterialView, ProjectView, RegisteredAs, RetainedWorktree, WorktreeView};
pub use relocate::{KnownCommits, RelocationPreview};
pub use roots::{Place, RemovalPreview, RootUsage};
pub use run::{RunFrame, RunView, Stopping};
pub use scan::{
    Completeness, LinkedFolder, MissingItem, MissingKind, ScanEvent, ScanReport, ScanSink,
    ScannedFolder, ScannedProject,
};
pub use search::{HitKind, SearchHit, SearchResults};
pub use settings::{GitTool, Tools, editor_not_set, git_program};
pub use task::{RunSummary, TaskBoard, TaskDraft, TaskSeen, TaskSuggestion, TaskView};
pub use updates::{Change, Subscription, Update};

use crate::adapters::clock::Clock;
use crate::adapters::fs::discover::Limits;
use crate::adapters::git::GitReader;
use crate::adapters::sqlite::{HeldWorktree, ProjectStore};
use crate::domain::catalog::{MaterialLink, Project, Root, Worktree};
use crate::domain::ids::{ProjectId, RootId};
use crate::domain::scan::Readings;
use crate::error::{AppError, AppResult};

pub struct App {
    store: ProjectStore,
    git: RwLock<Arc<dyn GitReader>>,
    clock: Arc<dyn Clock>,
    limits: Limits,
    readings: Readings,
    scans: scan::Registry,
    updates: updates::Updates,
    watching: watch::Watching,
    runs: Arc<run::Runs>,
    session: Mutex<Session>,
}

/// 只在本次运行期间有效的信息，不入库。
#[derive(Default)]
struct Session {
    reports: HashMap<RootId, ScanReport>,
    strays: HashMap<ProjectId, Strays>,
    folders: folders::FolderIndex,
    diffs: compare::DiffCache,
}

/// 属于某个仓库、但没有登记在它名下的工作树。每次核实仓库后整体更新。
#[derive(Default)]
struct Strays {
    /// 得知这些情况的那次读取。较早的读取不能盖掉较晚的。
    reading: u64,
    /// Git 登记了、但位于所有工作区之外。只提示位置，不访问。
    outside: Vec<String>,
    /// 仍登记在其他项目里。
    held: Vec<HeldWorktree>,
}

impl App {
    pub fn new(store: ProjectStore, git: Arc<dyn GitReader>, clock: Arc<dyn Clock>) -> Self {
        Self {
            store,
            git: RwLock::new(git),
            clock,
            limits: Limits::default(),
            readings: Readings::default(),
            scans: scan::Registry::default(),
            updates: updates::Updates::default(),
            watching: watch::Watching::default(),
            runs: Arc::default(),
            session: Mutex::default(),
        }
    }

    pub fn git(&self) -> Arc<dyn GitReader> {
        Arc::clone(&self.git.read().unwrap())
    }

    pub fn replace_git(&self, git: Arc<dyn GitReader>) {
        *self.git.write().unwrap() = git;
        self.updates.publish(Change::Catalog);
    }

    /// 订阅之后发生的变化。应先订阅，再取快照。
    pub fn subscribe(&self) -> Subscription {
        self.updates.subscribe()
    }

    pub async fn roots(&self) -> AppResult<Vec<Root>> {
        Ok(self.store.roots().await?)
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
        let strays = session.strays.get(project);
        strays
            .map(|known| known.outside.clone())
            .unwrap_or_default()
    }

    /// 属于这个仓库，但仍登记在其他项目里的工作树。同样要核实过仓库之后才知道。
    pub fn worktrees_held(&self, project: &ProjectId) -> Vec<HeldWorktree> {
        let session = self.session.lock().unwrap();
        let strays = session.strays.get(project);
        strays.map(|known| known.held.clone()).unwrap_or_default()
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
