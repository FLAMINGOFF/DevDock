//! 集成测试的公共设施。所有仓库与资料都在临时目录里现场生成，不使用任何真实项目。
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use devdock_core::adapters::clock::Clock;
use devdock_core::adapters::git::cli::GitLimits;
use devdock_core::adapters::git::{
    CommitInfo, FileChange, GitCli, GitReader, GitResult, GitVersion, ListedWorktree, LocalSide,
    RepoIdentity, WorktreeStatus,
};
use devdock_core::adapters::sqlite::{LinkSeen, ProjectStore};
use devdock_core::app::{Comparison, Revision, ScanReport};
use devdock_core::domain::catalog::{MaterialLink, Project};
use devdock_core::domain::ids::{ProjectId, RootId};
use devdock_core::domain::oid::{HexPrefix, ObjectKind, Oid};
use devdock_core::{App, AppResult};
use tokio::sync::Notify;

/// 一个临时工作区和放在它旁边的数据文件。
pub struct Bench {
    dir: tempfile::TempDir,
    clock: Arc<ManualClock>,
}

impl Bench {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("work")).unwrap();
        Self {
            dir,
            clock: Arc::new(ManualClock(AtomicI64::new(1_800_000_000_000))),
        }
    }

    /// 工作区根目录。
    pub fn work(&self) -> PathBuf {
        self.dir.path().join("work")
    }

    /// 工作区之外的位置。
    pub fn outside(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    pub fn database(&self) -> PathBuf {
        self.dir.path().join("devdock.sqlite3")
    }

    /// 打开应用核心。重复调用等于重启应用。
    pub fn open(&self) -> App {
        self.open_with(Arc::new(GitCli::detect()))
    }

    pub fn open_with(&self, git: Arc<dyn GitReader>) -> App {
        let store = ProjectStore::open(&self.database()).unwrap();
        App::new(store, git, Arc::clone(&self.clock) as Arc<dyn Clock>)
    }

    pub fn now(&self) -> i64 {
        self.clock.now_ms()
    }

    /// 让时间前进。
    pub fn advance(&self, time: Duration) {
        self.clock
            .0
            .fetch_add(time.as_millis() as i64, Ordering::SeqCst);
    }

    /// 把时间往回调，相当于系统校正了时钟。
    pub fn turn_back(&self, time: Duration) {
        self.clock
            .0
            .fetch_sub(time.as_millis() as i64, Ordering::SeqCst);
    }

    pub fn repo(&self, name: &str) -> Repo {
        Repo::init(self.work().join(name))
    }

    pub fn folder(&self, name: &str, files: &[&str]) -> PathBuf {
        let dir = self.work().join(name);
        std::fs::create_dir_all(&dir).unwrap();
        for file in files {
            std::fs::write(dir.join(file), "合成资料，仅供测试。\n").unwrap();
        }
        dir
    }
}

/// 每次读取前进 1 毫秒，便于检查先后顺序。
pub struct ManualClock(AtomicI64);

impl Clock for ManualClock {
    fn now_ms(&self) -> i64 {
        self.0.fetch_add(1, Ordering::SeqCst)
    }
}

pub struct Repo {
    pub dir: PathBuf,
}

impl Repo {
    pub fn init(dir: PathBuf) -> Self {
        std::fs::create_dir_all(&dir).unwrap();
        let repo = Self { dir };
        repo.git(&["init", "--quiet", "--initial-branch=main"]);
        repo
    }

    /// 用固定身份和干净配置运行 Git，不受测试机器设置影响。
    pub fn git(&self, args: &[&str]) -> String {
        git_in(&self.dir, args)
    }

    pub fn write(&self, path: &str, text: &str) {
        write(&self.dir, path, text);
    }

    /// 写入文件并提交，返回真实的提交编号。
    pub fn commit(&self, message: &str, files: &[(&str, &str)]) -> Oid {
        for (path, text) in files {
            self.write(path, text);
        }
        self.git(&["add", "--all"]);
        self.git(&["commit", "--quiet", "--allow-empty", "-m", message]);
        self.head()
    }

    pub fn head(&self) -> Oid {
        Oid::parse(&self.git(&["rev-parse", "HEAD"])).unwrap()
    }

    pub fn detached_worktree(&self, dir: &Path) -> Repo {
        let target = dir.to_str().unwrap();
        self.git(&["worktree", "add", "--quiet", "--detach", target, "HEAD"]);
        Repo { dir: dir.into() }
    }
}

pub fn write(dir: &Path, path: &str, text: &str) {
    let file = dir.join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

/// 在目录之间建立链接。Windows 上用无需管理员权限的目录联接。
pub fn link_dir(target: &Path, link: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
    #[cfg(windows)]
    {
        let status = Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .args([link, target])
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success());
    }
}

pub fn git_in(dir: &Path, args: &[&str]) -> String {
    let mut command = Command::new("git");
    for (name, _) in std::env::vars() {
        if name.starts_with("GIT_") {
            command.env_remove(name);
        }
    }
    let output = command
        .current_dir(dir)
        .args(["-c", "core.autocrlf=false", "-c", "commit.gpgsign=false"])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "Demo")
        .env("GIT_AUTHOR_EMAIL", "demo@example.invalid")
        .env("GIT_COMMITTER_NAME", "Demo")
        .env("GIT_COMMITTER_EMAIL", "demo@example.invalid")
        .output()
        .expect("测试需要系统 Git");
    assert!(
        output.status.success(),
        "git {args:?}：{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout)
        .trim_end()
        .to_owned()
}

pub fn short(oid: &Oid) -> &str {
    &oid.as_str()[..7]
}

/// 仓库里确定不存在的短号。
pub fn absent_prefix(repo: &Repo) -> String {
    (0..)
        .map(|number| format!("{number:06x}e"))
        .find(|hex| {
            repo.git(&["rev-parse", &format!("--disambiguate={hex}")])
                .is_empty()
        })
        .unwrap()
}

pub async fn add_root(app: &App, dir: &Path) -> RootId {
    app.add_root(dir).await.unwrap().id
}

pub async fn scan(app: &App, root: &RootId) -> ScanReport {
    app.scan_root(root, Arc::new(|_| {})).await.unwrap()
}

/// 添加工作区、扫描，并允许读取指定目录的 Git 状态。
pub async fn scan_allowing(app: &App, dir: &Path, project: &str) -> (RootId, Project) {
    let root = add_root(app, dir).await;
    scan(app, &root).await;
    let found = project_at(app, project).await;
    let outcome = app.set_git_access(&found.id, true).await.unwrap();
    assert!(outcome.issue.is_none(), "{:?}", outcome.issue);
    (root, app.project(&outcome.project_id).await.unwrap())
}

pub async fn project_at(app: &App, name: &str) -> Project {
    let projects = app.projects().await.unwrap();
    projects
        .into_iter()
        .find(|project| project.key.name() == name)
        .unwrap_or_else(|| panic!("没有找到项目 {name}"))
}

pub async fn material(app: &App, project: &ProjectId, name: &str) -> MaterialLink {
    let links = app.materials(project).await.unwrap();
    links
        .into_iter()
        .find(|link| link.key.name() == name)
        .unwrap_or_else(|| panic!("没有找到资料 {name}"))
}

/// 界面上看到的关联状态，随决定一起提交。
pub fn seen(link: &MaterialLink) -> LinkSeen {
    LinkSeen {
        state: link.state,
        oid: link.oid.clone(),
    }
}

/// 比较两个提交，返回第一页。
pub async fn compare(
    app: &App,
    project: &ProjectId,
    from: &Oid,
    to: &Oid,
) -> AppResult<Comparison> {
    let at = |oid: &Oid| Revision::Commit { oid: oid.clone() };
    app.compare_revisions(project, &at(from), &at(to), 0).await
}

/// 记录每次查询的目录，用来证明未许可的项目没有运行过 Git。
///
/// 还可以让下一次仓库身份、工作树列表、状态、HEAD 或短号查询在读完之后停住，模拟迟到的结果。
pub struct RecordingGit {
    inner: GitCli,
    calls: Mutex<Vec<PathBuf>>,
    pub hold_next_identity: AtomicBool,
    pub hold_next_listing: AtomicBool,
    pub hold_next_status: AtomicBool,
    pub hold_next_head: AtomicBool,
    pub hold_next_lookup: AtomicBool,
    pub held: Notify,
    pub release: Notify,
}

impl RecordingGit {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            inner: GitCli::detect(),
            calls: Mutex::default(),
            hold_next_identity: AtomicBool::new(false),
            hold_next_listing: AtomicBool::new(false),
            hold_next_status: AtomicBool::new(false),
            hold_next_head: AtomicBool::new(false),
            hold_next_lookup: AtomicBool::new(false),
            held: Notify::new(),
            release: Notify::new(),
        })
    }

    pub fn dirs(&self) -> Vec<PathBuf> {
        self.calls.lock().unwrap().clone()
    }

    fn note(&self, dir: &Path) {
        self.calls.lock().unwrap().push(dir.to_path_buf());
    }

    /// 等到有一次查询停住。
    pub async fn until_held(&self) {
        let held = tokio::time::timeout(Duration::from_secs(20), self.held.notified());
        held.await.expect("应当停在读取之后");
    }

    async fn pause(&self, wanted: &AtomicBool) {
        if wanted.swap(false, Ordering::SeqCst) {
            self.held.notify_one();
            self.release.notified().await;
        }
    }
}

#[async_trait]
impl GitReader for RecordingGit {
    fn program(&self) -> Option<&Path> {
        self.inner.program()
    }
    async fn version(&self) -> GitResult<GitVersion> {
        self.inner.version().await
    }
    async fn identify(&self, dir: &Path) -> GitResult<RepoIdentity> {
        self.note(dir);
        let identity = self.inner.identify(dir).await;
        self.pause(&self.hold_next_identity).await;
        identity
    }
    async fn worktrees(&self, dir: &Path) -> GitResult<Vec<ListedWorktree>> {
        self.note(dir);
        let listed = self.inner.worktrees(dir).await;
        self.pause(&self.hold_next_listing).await;
        listed
    }
    async fn status(&self, dir: &Path) -> GitResult<WorktreeStatus> {
        self.note(dir);
        let status = self.inner.status(dir).await;
        self.pause(&self.hold_next_status).await;
        status
    }
    async fn head(&self, dir: &Path) -> GitResult<Option<Oid>> {
        self.note(dir);
        let head = self.inner.head(dir).await;
        self.pause(&self.hold_next_head).await;
        head
    }
    async fn objects_with_prefix(
        &self,
        dir: &Path,
        prefix: &HexPrefix,
    ) -> GitResult<Vec<(Oid, ObjectKind)>> {
        self.note(dir);
        let found = self.inner.objects_with_prefix(dir, prefix).await;
        self.pause(&self.hold_next_lookup).await;
        found
    }
    async fn commits(&self, dir: &Path, oids: &[Oid]) -> GitResult<Vec<CommitInfo>> {
        self.note(dir);
        self.inner.commits(dir, oids).await
    }
    async fn history(&self, dir: &Path, from: &Oid, limit: usize) -> GitResult<Vec<CommitInfo>> {
        self.note(dir);
        self.inner.history(dir, from, limit).await
    }
    async fn diff_commits(&self, dir: &Path, from: &Oid, to: &Oid) -> GitResult<Vec<FileChange>> {
        self.note(dir);
        self.inner.diff_commits(dir, from, to).await
    }
    async fn diff_local(&self, dir: &Path, side: LocalSide) -> GitResult<Vec<FileChange>> {
        self.note(dir);
        self.inner.diff_local(dir, side).await
    }
    async fn divergence(&self, dir: &Path, from: &Oid, to: &Oid) -> GitResult<(u64, u64)> {
        self.note(dir);
        self.inner.divergence(dir, from, to).await
    }
}

/// 没有安装 Git 的环境。
pub fn no_git() -> Arc<dyn GitReader> {
    Arc::new(GitCli::with_program(None, GitLimits::default()))
}
