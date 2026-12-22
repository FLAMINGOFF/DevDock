//! 根据文件变化刷新。
//!
//! 工作区和各项目的上级目录只看增删，用来发现新项目和移走的目录。界面正在显示的那个工作树
//! 才会完整监听。监听失败或系统丢事件都不影响其他功能，手动刷新始终可用。

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use tokio::sync::Notify;
use tokio::task::JoinSet;
use tokio::time::{Instant, sleep_until};

use super::access::{containing, verify_in_roots};
use super::updates::Change;
use super::{App, blocking};
use crate::adapters::fs::watch::{Depth, FolderWatch, Seen};
use crate::adapters::fs::{self};
use crate::domain::catalog::{Catalog, GitAccess};
use crate::domain::ids::{ProjectId, RootId, WorktreeId};
use crate::domain::location::PathKey;
use crate::error::{AppError, AppResult};

/// 安静这么久之后再刷新，把一连串写入合并成一次。
const QUIET: Duration = Duration::from_millis(300);
/// 持续写入时最多等这么久。
const LONGEST: Duration = Duration::from_secs(2);
/// 同一个工作区两次自动扫描的最短间隔。
const RESCAN: Duration = Duration::from_secs(5);
/// 目录的修改时间可能略早于实际时刻。
const COARSE: Duration = Duration::from_millis(50);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Signal {
    /// 登记内容变了，监听的目录可能需要调整。
    Layout,
    /// 这个目录的第一层有增删或改名。
    Entries(PathBuf),
    /// 丢过事件，全部工作区都要重新核对。
    Lost,
    /// 正在显示的普通目录变了。
    Folder(ProjectId),
    /// 正在显示的仓库切换了提交、分支，或增减了工作树。
    Repository(ProjectId),
    /// 正在显示的工作树里有文件变了。
    Files(ProjectId, WorktreeId),
}

#[derive(Default)]
pub(super) struct Watching {
    inbox: Arc<Inbox>,
    active: Mutex<Active>,
}

#[derive(Default)]
struct Active {
    /// 每次切换加一。较慢的旧请求完成时已不是最新，直接作废。
    turn: u64,
    watch: Option<FolderWatch>,
}

impl Watching {
    fn begin(&self) -> u64 {
        let mut active = self.active.lock().unwrap();
        active.turn += 1;
        active.watch = None;
        active.turn
    }

    fn install(&self, turn: u64, watch: FolderWatch) {
        let mut active = self.active.lock().unwrap();
        if active.turn == turn {
            active.watch = Some(watch);
        }
    }
}

/// 合并连续到来的变化。相同的变化只留一份，写入再多也不会占用更多内存。
#[derive(Default)]
struct Inbox {
    pending: Mutex<Pending>,
    arrived: Notify,
}

#[derive(Default)]
struct Pending {
    signals: HashSet<Signal>,
    /// 最早和最近一次变化的时间。
    span: Option<(Instant, Instant)>,
}

impl Inbox {
    fn put(&self, signal: Signal) {
        let now = Instant::now();
        let mut pending = self.pending.lock().unwrap();
        pending.signals.insert(signal);
        pending.span = Some((pending.span.map_or(now, |(first, _)| first), now));
        self.arrived.notify_one();
    }

    async fn next_batch(&self) -> HashSet<Signal> {
        loop {
            let ready = {
                let mut pending = self.pending.lock().unwrap();
                let ready = pending
                    .span
                    .map(|(first, last)| (last + QUIET).min(first + LONGEST));
                if ready.is_some_and(|at| at <= Instant::now()) {
                    return std::mem::take(&mut *pending).signals;
                }
                ready
            };
            match ready {
                Some(at) => sleep_until(at).await,
                None => self.arrived.notified().await,
            }
        }
    }
}

/// 等待执行的自动扫描。
#[derive(Default)]
struct Rescans {
    due: HashMap<RootId, Instant>,
    started: HashMap<RootId, Instant>,
}

impl Rescans {
    fn request(&mut self, root: RootId) {
        let now = Instant::now();
        let at = self
            .started
            .get(&root)
            .map_or(now, |started| (*started + RESCAN).max(now));
        self.due.entry(root).or_insert(at);
    }

    async fn wait(&self) {
        match self.due.values().min() {
            Some(at) => sleep_until(*at).await,
            None => std::future::pending().await,
        }
    }

    fn take_ready(&mut self) -> Vec<RootId> {
        let now = Instant::now();
        let ready: Vec<_> = self
            .due
            .extract_if(|_, at| *at <= now)
            .map(|(root, _)| root)
            .collect();
        for root in &ready {
            self.started.insert(root.clone(), now);
        }
        ready
    }
}

/// 只看第一层的目录，以及它们变化时需要重新扫描的工作区。
#[derive(Default)]
struct Folders {
    watch: Option<FolderWatch>,
    dirs: HashMap<PathBuf, HashSet<RootId>>,
    /// 刚开始监听的目录，以及它们当时的修改时间。
    fresh: Vec<(PathBuf, SystemTime)>,
}

impl App {
    /// 后台持续核对：先检查一遍全部工作区，之后按文件变化刷新。中止这个任务即停止。
    pub async fn follow_changes(self: Arc<Self>) {
        let inbox = Arc::clone(&self.watching.inbox);
        let mut updates = self.subscribe();
        let mut rescans = Rescans::default();
        let mut running = JoinSet::new();
        // 先监听再扫描，这样扫描期间的变化也不会漏掉。
        let mut folders = self.watch_folders(Folders::default()).await;
        for root in self.roots().await.unwrap_or_default() {
            rescans.request(root.id);
        }
        // 扫描完成前也能搜索上次登记的资料。
        let _ = self.index_materials().await;
        loop {
            tokio::select! {
                update = updates.next() => match update {
                    Some(_) => inbox.put(Signal::Layout),
                    None => return,
                },
                signals = inbox.next_batch() => {
                    for signal in signals {
                        match signal {
                            Signal::Layout => {
                                folders = self.watch_folders(folders).await;
                                for root in self.changed_before_watching(&mut folders) {
                                    rescans.request(root);
                                }
                            }
                            Signal::Entries(dir) => {
                                for root in folders.dirs.get(&dir).into_iter().flatten() {
                                    rescans.request(root.clone());
                                }
                            }
                            Signal::Lost => {
                                folders = Folders::default();
                                inbox.put(Signal::Layout);
                                for root in self.roots().await.unwrap_or_default() {
                                    rescans.request(root.id);
                                }
                            }
                            signal => self.announce(signal).await,
                        }
                    }
                }
                () = rescans.wait() => {
                    for root in rescans.take_ready() {
                        if self.scans.is_running(&root) {
                            rescans.request(root);
                            continue;
                        }
                        let app = Arc::clone(&self);
                        running.spawn(async move {
                            let _ = app.scan_root(&root, Arc::new(|_| {})).await;
                        });
                    }
                }
                Some(_) = running.join_next() => {}
            }
        }
    }

    async fn announce(&self, signal: Signal) {
        match signal {
            Signal::Folder(project_id) => self.updates.publish(Change::Project { project_id }),
            Signal::Files(project_id, worktree_id) => self.updates.publish(Change::Worktree {
                project_id,
                worktree_id,
            }),
            // 核对失败时也要通知，由项目页显示原因。
            Signal::Repository(project_id) if self.refresh_project(&project_id).await.is_err() => {
                self.updates.publish(Change::Project { project_id });
            }
            _ => {}
        }
    }

    /// 新监听的目录如果在上次开始扫描之后变过，这些变化可能没有被任何一方看到。
    fn changed_before_watching(&self, folders: &mut Folders) -> HashSet<RootId> {
        let mut outdated = HashSet::new();
        for (dir, modified) in std::mem::take(&mut folders.fresh) {
            for root in folders.dirs.get(&dir).into_iter().flatten() {
                let scanned = self.scans.last_started(root);
                if scanned.is_some_and(|started| modified + COARSE >= started) {
                    outdated.insert(root.clone());
                }
            }
        }
        outdated
    }

    /// 按当前登记的内容调整监听的目录。
    async fn watch_folders(&self, mut folders: Folders) -> Folders {
        let Ok(catalog) = self.store.catalog().await else {
            return folders;
        };
        let inbox = Arc::clone(&self.watching.inbox);
        let work = blocking(move || {
            let wanted = wanted_folders(&catalog);
            let watch = match &mut folders.watch {
                Some(watch) => watch,
                None => folders
                    .watch
                    .insert(FolderWatch::new(move |seen| match seen {
                        Seen::Entry(path) => {
                            if let Some(parent) = path.parent() {
                                inbox.put(Signal::Entries(parent.to_path_buf()));
                            }
                        }
                        Seen::Content(_) => {}
                        Seen::Lost => inbox.put(Signal::Lost),
                    })?),
            };
            for dir in folders.dirs.keys() {
                if !wanted.contains_key(dir) {
                    watch.remove(dir);
                }
            }
            let known = std::mem::take(&mut folders.dirs);
            for (dir, roots) in wanted {
                if !known.contains_key(&dir) {
                    if watch.add(&dir, Depth::Entries).is_err() {
                        continue;
                    }
                    let modified = std::fs::metadata(&dir).and_then(|dir| dir.modified());
                    folders.fresh.extend(modified.map(|at| (dir.clone(), at)));
                }
                folders.dirs.insert(dir, roots);
            }
            Ok::<_, AppError>(folders)
        });
        work.await.unwrap_or_default()
    }

    /// 界面开始显示这个项目。只监听它的一个工作树，之前的监听随即停止。
    pub async fn watch_project(
        &self,
        id: &ProjectId,
        worktree: Option<&WorktreeId>,
    ) -> AppResult<()> {
        let turn = self.watching.begin();
        let project = self.store.project(id).await?;
        let roots = self.store.roots().await?;
        let inbox = Arc::clone(&self.watching.inbox);
        let id = id.clone();
        let watch = match worktree {
            Some(worktree) if project.git_access == GitAccess::Allowed => {
                let tree = self.git_scope(&id, Some(worktree)).await?.dir;
                let common = self.git().identify(&tree).await?.common_dir;
                let worktree = worktree.clone();
                blocking(move || {
                    // 链接工作树的提交和分支记录在主仓库里。它不在工作区内时不监听。
                    let common = fs::locate(&common)
                        .ok()
                        .filter(|key| containing(&roots, key).is_some())
                        .map(|key| key.as_path().to_path_buf())
                        .filter(|dir| !dir.starts_with(&tree));
                    let dirs: Vec<_> = std::iter::once(tree.clone())
                        .chain(common.clone())
                        .collect();
                    let mut watch = FolderWatch::new(move |seen| {
                        let files = Signal::Files(id.clone(), worktree.clone());
                        let repository = Signal::Repository(id.clone());
                        match seen {
                            Seen::Entry(path) | Seen::Content(path) => {
                                match area(&tree, common.as_deref(), path) {
                                    Some(Area::Files) => inbox.put(files),
                                    Some(Area::Repository) => inbox.put(repository),
                                    None => {}
                                }
                            }
                            Seen::Lost => {
                                inbox.put(files);
                                inbox.put(repository);
                            }
                        }
                    })?;
                    for dir in dirs {
                        watch.add(&dir, Depth::Tree)?;
                    }
                    Ok::<_, AppError>(watch)
                })
                .await?
            }
            _ => {
                let dir = verify_in_roots(&roots, &project.key).await?;
                blocking(move || {
                    let mut watch =
                        FolderWatch::new(move |_| inbox.put(Signal::Folder(id.clone())))?;
                    watch.add(&dir, Depth::Entries)?;
                    Ok::<_, AppError>(watch)
                })
                .await?
            }
        };
        self.watching.install(turn, watch);
        Ok(())
    }

    /// 界面离开了项目页。
    pub fn unwatch_project(&self) {
        self.watching.begin();
    }
}

/// 各工作区，以及区内每个项目的上级目录。
fn wanted_folders(catalog: &Catalog) -> HashMap<PathBuf, HashSet<RootId>> {
    let mut wanted: HashMap<PathBuf, HashSet<RootId>> = HashMap::new();
    let mut want = |base: &PathKey, key: &PathKey, root: &RootId| {
        if let Ok(dir) = fs::verify(base, key) {
            wanted.entry(dir).or_default().insert(root.clone());
        }
    };
    for root in &catalog.roots {
        want(&root.key, &root.key, &root.id);
        for project in &catalog.projects {
            let parent = project.key.parent();
            if let Some(parent) = parent.filter(|parent| root.key.contains(parent)) {
                want(&root.key, &parent, &root.id);
            }
        }
    }
    wanted
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Area {
    Files,
    Repository,
}

/// 变化落在工作树的文件里，还是仓库的元数据里。无关紧要的内部文件返回空。
fn area(tree: &Path, common: Option<&Path>, path: &Path) -> Option<Area> {
    if let Some(inner) = common.and_then(|common| path.strip_prefix(common).ok()) {
        return git_area(inner);
    }
    let inner = path.strip_prefix(tree).unwrap_or(path);
    let mut parts = inner.components();
    match parts.next() {
        Some(first) if first.as_os_str() == ".git" => git_area(parts.as_path()),
        _ => Some(Area::Files),
    }
}

fn git_area(inner: &Path) -> Option<Area> {
    if inner
        .extension()
        .is_some_and(|extension| extension == "lock")
    {
        return None;
    }
    let parts: Vec<_> = inner.iter().filter_map(|part| part.to_str()).collect();
    match parts[..] {
        ["index"] | ["worktrees", _, "index"] => Some(Area::Files),
        // `.git` 自身出现或消失。
        [] | ["HEAD" | "packed-refs"] | ["refs" | "reftable", ..] => Some(Area::Repository),
        ["worktrees"] | ["worktrees", _] | ["worktrees", _, "HEAD"] => Some(Area::Repository),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_meaningful_git_files_count() {
        let tree = Path::new("/work/app");
        let at = |path: &str| area(tree, None, &tree.join(path));
        assert_eq!(at("src/main.rs"), Some(Area::Files));
        assert_eq!(at(".gitignore"), Some(Area::Files));
        assert_eq!(at(".git/index"), Some(Area::Files));
        assert_eq!(at(".git/HEAD"), Some(Area::Repository));
        assert_eq!(at(".git/refs/heads/feature/x"), Some(Area::Repository));
        assert_eq!(at(".git/worktrees/app-b"), Some(Area::Repository));
        for noise in [
            ".git/index.lock",
            ".git/HEAD.lock",
            ".git/objects/ab/cdef",
            ".git/logs/HEAD",
            ".git/FETCH_HEAD",
            ".git/COMMIT_EDITMSG",
            ".git/worktrees/app-b/logs/HEAD",
        ] {
            assert_eq!(at(noise), None, "{noise}");
        }
    }

    #[test]
    fn linked_worktrees_follow_the_shared_directory() {
        let tree = Path::new("/work/app-b");
        let common = Path::new("/work/app/.git");
        let at = |path: &str| area(tree, Some(common), Path::new(path));
        assert_eq!(at("/work/app-b/a.txt"), Some(Area::Files));
        assert_eq!(at("/work/app-b/.git"), Some(Area::Repository));
        assert_eq!(at("/work/app/.git/refs/heads/main"), Some(Area::Repository));
        assert_eq!(
            at("/work/app/.git/worktrees/app-b/index"),
            Some(Area::Files)
        );
        assert_eq!(at("/work/app/.git/objects/pack/x.pack"), None);
    }

    #[tokio::test(start_paused = true)]
    async fn a_burst_becomes_one_batch_and_constant_writes_still_surface() {
        let inbox = Arc::new(Inbox::default());
        let writer = Arc::clone(&inbox);
        tokio::spawn(async move {
            for _ in 0..100 {
                writer.put(Signal::Lost);
                writer.put(Signal::Layout);
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        });
        let start = Instant::now();
        assert_eq!(inbox.next_batch().await.len(), 2);
        assert_eq!(start.elapsed(), LONGEST);

        let quiet = Inbox::default();
        quiet.put(Signal::Layout);
        quiet.put(Signal::Layout);
        let start = Instant::now();
        assert_eq!(quiet.next_batch().await.len(), 1);
        assert_eq!(start.elapsed(), QUIET);
    }

    #[tokio::test(start_paused = true)]
    async fn automatic_scans_of_one_root_keep_their_distance() {
        let mut rescans = Rescans::default();
        let root = RootId::new();
        rescans.request(root.clone());
        rescans.wait().await;
        assert_eq!(rescans.take_ready(), std::slice::from_ref(&root));
        let start = Instant::now();
        rescans.request(root.clone());
        rescans.request(root.clone());
        assert!(rescans.take_ready().is_empty());
        rescans.wait().await;
        assert_eq!(start.elapsed(), RESCAN);
        assert_eq!(rescans.take_ready(), [root]);
    }
}
