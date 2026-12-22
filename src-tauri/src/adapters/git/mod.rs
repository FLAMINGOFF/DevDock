//! 系统 Git 的只读查询。
//!
//! 调用方必须先取得用户对该项目的 Git 查询许可，见 `app::access`。

pub mod cli;
mod parse;

use std::path::{Path, PathBuf};

use async_trait::async_trait;
use serde::Serialize;
use ts_rs::TS;

pub use cli::GitCli;

use crate::domain::oid::{HexPrefix, ObjectKind, Oid};
use crate::error::{AppError, ErrorCode};

pub type GitResult<T> = Result<T, GitError>;

#[derive(Debug, Clone, thiserror::Error)]
pub enum GitError {
    #[error("没有找到系统 Git。安装 Git 或在设置中指定位置后可查看版本信息，其余功能不受影响。")]
    Missing,
    #[error("Git {found} 版本过旧，需要 {needed} 或更高版本。")]
    Unsupported {
        found: GitVersion,
        needed: GitVersion,
    },
    #[error("这个目录不是有效的 Git 仓库，或仓库数据已损坏。")]
    NotARepository,
    #[error(
        "目录的所有者与当前用户不同，Git 拒绝读取。确认来源可信后，可按 Git 的提示配置 safe.directory。"
    )]
    Untrusted,
    #[error("工作目录不存在：{0}")]
    MissingDirectory(PathBuf),
    #[error("Git 查询超时，已停止本次查询。")]
    Timeout,
    #[error("Git 输出超过上限，已停止本次查询。")]
    TooLarge,
    #[error("Git 查询失败：{0}")]
    Failed(String),
    #[error("无法识别 Git 的输出：{0}")]
    Unexpected(&'static str),
}

impl From<GitError> for AppError {
    fn from(error: GitError) -> Self {
        let code = match &error {
            GitError::Missing => ErrorCode::GitMissing,
            GitError::Unsupported { .. } => ErrorCode::GitUnsupported,
            GitError::NotARepository => ErrorCode::NotARepository,
            GitError::Untrusted => ErrorCode::GitUntrusted,
            GitError::MissingDirectory(_) => ErrorCode::PathMissing,
            GitError::Timeout => ErrorCode::GitTimeout,
            GitError::TooLarge => ErrorCode::GitTooLarge,
            GitError::Failed(_) | GitError::Unexpected(_) => ErrorCode::GitFailed,
        };
        AppError::new(code, error.to_string())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct GitVersion {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl std::fmt::Display for GitVersion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoIdentity {
    /// 公共 Git 目录。同一仓库的所有工作树都相同，用它判断归属。
    pub common_dir: PathBuf,
    /// 裸仓库没有顶层目录。
    pub top_level: Option<PathBuf>,
}

/// `git worktree list` 中的一条登记。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ListedWorktree {
    pub path: PathBuf,
    pub bare: bool,
    /// 空仓库没有 HEAD 提交。
    pub head: Option<Oid>,
    /// 去掉 `refs/heads/` 的分支名，分离 HEAD 时为空。
    pub branch: Option<String>,
    pub locked: Option<String>,
    pub prunable: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WorktreeStatus {
    pub head: Option<Oid>,
    pub branch: Option<String>,
    pub files: Vec<StatusEntry>,
}

/// 每个路径一条。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusEntry {
    /// 相对工作树根，`/` 分隔。
    pub path: String,
    pub old_path: Option<String>,
    pub staged: Option<ChangeKind>,
    pub unstaged: Option<ChangeKind>,
    /// 从索引移除、又留在磁盘上的文件，同时是暂存的删除和未跟踪。
    pub untracked: bool,
    pub conflicted: bool,
}

impl StatusEntry {
    /// 没有逐个列出文件的未跟踪目录，路径以 `/` 结尾。里面是另一个仓库，或者文件太多。
    pub fn is_folder(&self) -> bool {
        self.path.ends_with('/')
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ChangeKind {
    Modified,
    TypeChanged,
    Added,
    Deleted,
    Renamed,
    Copied,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FileChange {
    pub path: String,
    pub old_path: Option<String>,
    /// 二进制文件没有行数。
    pub lines: Option<LineCount>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
pub struct LineCount {
    pub added: u64,
    pub deleted: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CommitInfo {
    pub oid: Oid,
    /// Git 给出的唯一缩写。短号冲突时会自动变长。
    pub short: String,
    pub committed_ms: i64,
    pub subject: String,
}

/// 本地改动的两段比较，互不合并。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalSide {
    /// HEAD 与暂存区。
    Staged,
    /// 暂存区与工作区。
    Unstaged,
}

#[async_trait]
pub trait GitReader: Send + Sync {
    /// 正在使用的程序。没有安装 Git 时为空。
    fn program(&self) -> Option<&Path>;

    async fn version(&self) -> GitResult<GitVersion>;

    async fn identify(&self, dir: &Path) -> GitResult<RepoIdentity>;

    async fn worktrees(&self, dir: &Path) -> GitResult<Vec<ListedWorktree>>;

    async fn status(&self, dir: &Path) -> GitResult<WorktreeStatus>;

    /// 当前检出的提交。空仓库返回空。
    async fn head(&self, dir: &Path) -> GitResult<Option<Oid>>;

    /// 列出以该前缀开头的全部本地对象，用于判断是否唯一。
    async fn objects_with_prefix(
        &self,
        dir: &Path,
        prefix: &HexPrefix,
    ) -> GitResult<Vec<(Oid, ObjectKind)>>;

    /// 查询若干提交的摘要。本地缺失的编号不会出现在结果里。
    async fn commits(&self, dir: &Path, oids: &[Oid]) -> GitResult<Vec<CommitInfo>>;

    async fn history(&self, dir: &Path, from: &Oid, limit: usize) -> GitResult<Vec<CommitInfo>>;

    async fn diff_commits(&self, dir: &Path, from: &Oid, to: &Oid) -> GitResult<Vec<FileChange>>;

    async fn diff_local(&self, dir: &Path, side: LocalSide) -> GitResult<Vec<FileChange>>;

    /// 两个提交各自独有的提交数，顺序为（仅在 from，仅在 to）。
    async fn divergence(&self, dir: &Path, from: &Oid, to: &Oid) -> GitResult<(u64, u64)>;
}
