//! 在授权根内发现项目标记。
//!
//! 只读目录项名称和 `.git` 文件的首行，不运行 Git，不进入 `.git`，也不跟随任何链接。

use std::fs::{self, DirEntry, FileType};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde::Serialize;
use ts_rs::TS;

use crate::domain::catalog::Membership;
use crate::domain::location::PathKey;
use crate::domain::marker::Marker;
use crate::error::ErrorCode;

#[derive(Debug, Clone)]
pub struct Limits {
    /// 根为第 0 级，默认向下看两级。
    pub depth: usize,
    /// 单个目录最多读取的条目数，超出时标明结果不完整。
    pub entries_per_dir: usize,
    pub workers: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            depth: 2,
            entries_per_dir: 5_000,
            workers: 4,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitMarker {
    /// `.git` 是目录，通常为主工作树。
    Directory,
    /// `.git` 文件指向某个仓库的 `worktrees/<名称>`。`common` 是该仓库公共目录的位置。
    Linked { common: PathKey },
    /// `.git` 文件指向别处，例如 `--separate-git-dir` 或裸仓库布局。
    Elsewhere { git_dir: Option<PathKey> },
}

impl GitMarker {
    fn membership(&self, dir: &PathKey) -> Membership {
        match self {
            Self::Directory => Membership::Repository(dir.child(".git")),
            Self::Linked { common } => Membership::Repository(common.clone()),
            Self::Elsewhere {
                git_dir: Some(git_dir),
            } => Membership::Repository(git_dir.clone()),
            Self::Elsewhere { git_dir: None } => Membership::Unclear,
        }
    }
}

#[derive(Debug, Clone)]
pub struct FoundProject {
    pub key: PathKey,
    pub rel: String,
    pub markers: Vec<Marker>,
    pub git: Option<GitMarker>,
}

impl FoundProject {
    pub fn membership(&self) -> Membership {
        let git = self.git.as_ref();
        git.map_or(Membership::None, |git| git.membership(&self.key))
    }
}

#[derive(Debug, Clone)]
pub struct FoundFolder {
    pub key: PathKey,
    pub rel: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum SkipReason {
    Dependencies,
    BuildOutput,
    Hidden,
    Link,
    Submodule,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Skipped {
    pub rel: String,
    pub reason: SkipReason,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Issue {
    /// 相对根的路径，根自身为空串。
    pub rel: String,
    pub code: ErrorCode,
    pub message: String,
}

#[derive(Debug, Default)]
pub struct Discovery {
    pub projects: Vec<FoundProject>,
    /// 没有项目标记的普通目录。
    pub folders: Vec<FoundFolder>,
    pub skipped: Vec<Skipped>,
    pub issues: Vec<Issue>,
    pub cancelled: bool,
}

struct Pending {
    key: PathKey,
    rel: String,
    depth: usize,
    /// 已在某个项目内部。此时只有独立的 `.git` 才算另一个项目。
    inside: bool,
}

struct Listing {
    markers: Vec<Marker>,
    git: Option<GitEntry>,
    dirs: Vec<String>,
    skipped: Vec<(String, SkipReason)>,
    unreadable: Vec<String>,
    truncated: bool,
}

enum GitEntry {
    Marker(GitMarker),
    Submodule,
}

/// 逐级枚举。`cancelled` 在每个目录开始前和每一级结束后检查，取消时返回已经核实的部分。
pub fn discover(
    root: &PathKey,
    limits: &Limits,
    cancelled: &(dyn Fn() -> bool + Sync),
    progress: &(dyn Fn(usize, usize) + Sync),
) -> Discovery {
    let mut found = Discovery::default();
    let mut visited = 0;
    let mut level = vec![Pending {
        key: root.clone(),
        rel: String::new(),
        depth: 0,
        inside: false,
    }];
    while !level.is_empty() {
        let listings = parallel(&level, limits.workers, |item| {
            (!cancelled()).then(|| list(item.key.as_path(), limits.entries_per_dir))
        });
        let mut next = Vec::new();
        for (item, listing) in level.into_iter().zip(listings) {
            match listing {
                None => found.cancelled = true,
                Some(Err(error)) => found.issues.push(issue(&item.rel, &error)),
                Some(Ok(listing)) => {
                    visited += 1;
                    absorb(&mut found, &mut next, item, listing, limits.depth);
                }
            }
        }
        progress(visited, found.projects.len());
        // 最后一级读完之后才停止，同样算没有做完。
        found.cancelled |= cancelled();
        if found.cancelled {
            break;
        }
        level = next;
    }
    found
}

fn absorb(
    found: &mut Discovery,
    next: &mut Vec<Pending>,
    item: Pending,
    listing: Listing,
    max_depth: usize,
) {
    for name in listing.unreadable {
        found.issues.push(Issue {
            rel: join(&item.rel, &name),
            code: ErrorCode::InvalidInput,
            message: "名称含有无法表示的字符，已跳过。".into(),
        });
    }
    if listing.truncated {
        found.issues.push(Issue {
            rel: item.rel.clone(),
            code: ErrorCode::InvalidInput,
            message: "目录条目过多，只检查了前一部分。".into(),
        });
    }
    let is_repository = match &listing.git {
        Some(GitEntry::Submodule) => {
            found.skipped.push(Skipped {
                rel: item.rel,
                reason: SkipReason::Submodule,
            });
            return;
        }
        Some(GitEntry::Marker(_)) => true,
        None => false,
    };
    let is_project = is_repository || (!listing.markers.is_empty() && !item.inside);
    if is_project {
        let git = match listing.git {
            Some(GitEntry::Marker(marker)) => Some(marker),
            _ => None,
        };
        let mut markers = listing.markers;
        if git.is_some() {
            markers.insert(0, Marker::Git);
        }
        found.projects.push(FoundProject {
            key: item.key.clone(),
            rel: item.rel.clone(),
            markers,
            git,
        });
    } else if item.depth > 0 && !item.inside {
        found.folders.push(FoundFolder {
            key: item.key.clone(),
            rel: item.rel.clone(),
        });
    }
    // 仓库内部不再细分。只有选定的根自身就是仓库时，才继续找其中独立的仓库。
    if item.depth >= max_depth || (is_repository && item.depth > 0) {
        return;
    }
    let inside = item.inside || is_project;
    if !inside {
        found
            .skipped
            .extend(listing.skipped.into_iter().map(|(name, reason)| Skipped {
                rel: join(&item.rel, &name),
                reason,
            }));
    }
    next.extend(listing.dirs.into_iter().map(|name| Pending {
        key: item.key.child(&name),
        rel: join(&item.rel, &name),
        depth: item.depth + 1,
        inside,
    }));
}

/// 目录现在属于哪个仓库。同一个位置可能先后放过不同的仓库，读取之前先用它核对。
pub fn membership(dir: &PathKey) -> Membership {
    let kind = fs::symlink_metadata(dir.as_path().join(".git")).map(|meta| meta.file_type());
    match kind.and_then(|kind| git_entry(dir.as_path(), kind)) {
        Ok(Some(GitEntry::Marker(marker))) => marker.membership(dir),
        Ok(Some(GitEntry::Submodule) | None) => Membership::None,
        Err(error) if error.kind() == io::ErrorKind::NotFound => Membership::None,
        Err(_) => Membership::Unclear,
    }
}

/// 手工登记目录时的技术栈说明。没有项目标记时，退而参考网页和文档文件。
pub fn describe(dir: &PathKey, limits: &Limits) -> io::Result<Vec<Marker>> {
    let listing = list(dir.as_path(), limits.entries_per_dir)?;
    if !listing.markers.is_empty() {
        return Ok(listing.markers);
    }
    let mut hints = Vec::new();
    for entry in fs::read_dir(dir.as_path())?.take(limits.entries_per_dir) {
        let entry = entry?;
        if entry.file_type()?.is_file() {
            hints.extend(
                entry
                    .file_name()
                    .to_str()
                    .and_then(Marker::hint_from_file_name),
            );
        }
    }
    hints.sort_unstable();
    hints.dedup();
    Ok(hints)
}

/// 列出某个目录下的普通子目录，规则与扫描一致。用于单个项目的资料匹配。
pub fn sibling_folders(parent: &PathKey, limits: &Limits) -> io::Result<Vec<FoundFolder>> {
    let listing = list(parent.as_path(), limits.entries_per_dir)?;
    let items: Vec<FoundFolder> = listing
        .dirs
        .into_iter()
        .map(|name| FoundFolder {
            key: parent.child(&name),
            rel: name,
        })
        .collect();
    let plain = parallel(&items, limits.workers, |item| {
        list(item.key.as_path(), limits.entries_per_dir)
            .is_ok_and(|inner| inner.markers.is_empty() && inner.git.is_none())
    });
    Ok(items
        .into_iter()
        .zip(plain)
        .filter_map(|(item, plain)| plain.then_some(item))
        .collect())
}

fn list(dir: &Path, max_entries: usize) -> io::Result<Listing> {
    let mut listing = Listing {
        markers: Vec::new(),
        git: None,
        dirs: Vec::new(),
        skipped: Vec::new(),
        unreadable: Vec::new(),
        truncated: false,
    };
    for (index, entry) in fs::read_dir(dir)?.enumerate() {
        if index >= max_entries {
            listing.truncated = true;
            break;
        }
        let entry = entry?;
        let raw = entry.file_name();
        let Some(name) = raw.to_str() else {
            listing.unreadable.push(raw.to_string_lossy().into_owned());
            continue;
        };
        if name == ".git" {
            listing.git = git_entry(dir, entry.file_type()?)?;
            continue;
        }
        let kind = entry.file_type()?;
        if !kind.is_dir() && !kind.is_symlink() {
            listing.markers.extend(Marker::from_file_name(name));
            continue;
        }
        match skip_reason(name, &entry, kind.is_symlink()) {
            // 指向文件的链接不值得提示，只有指向目录的链接才算跳过了内容。
            Some(SkipReason::Link) if !points_to_dir(&entry) => {}
            Some(reason) => listing.skipped.push((name.to_owned(), reason)),
            None => listing.dirs.push(name.to_owned()),
        }
    }
    listing.markers.sort_unstable();
    listing.markers.dedup();
    listing.dirs.sort_unstable();
    listing.skipped.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    Ok(listing)
}

/// 读取 `dir` 里的 `.git`，`kind` 是它的类型。
fn git_entry(dir: &Path, kind: FileType) -> io::Result<Option<GitEntry>> {
    if kind.is_dir() {
        return Ok(Some(GitEntry::Marker(GitMarker::Directory)));
    }
    if kind.is_symlink() {
        return Ok(Some(GitEntry::Marker(GitMarker::Elsewhere {
            git_dir: None,
        })));
    }
    let mut text = String::new();
    // 内容不是合法文本时按普通文件处理，不当作仓库。
    if fs::File::open(dir.join(".git"))?
        .take(4096)
        .read_to_string(&mut text)
        .is_err()
    {
        return Ok(None);
    }
    Ok(parse_git_file(dir, &text))
}

fn parse_git_file(dir: &Path, text: &str) -> Option<GitEntry> {
    let target = text.lines().next()?.strip_prefix("gitdir:")?.trim();
    let git_dir: PathBuf = dir.join(target);
    let parent = git_dir.parent();
    let parent_is = |name: &str| parent.is_some_and(|dir| dir.ends_with(name));
    if parent_is("worktrees") {
        let common = parent.and_then(Path::parent).and_then(canonical_key);
        if let Some(common) = common {
            return Some(GitEntry::Marker(GitMarker::Linked { common }));
        }
    }
    // 子模块的数据位于上级仓库的 .git/modules 下，由上级仓库管理。
    let parts: Vec<_> = git_dir.iter().collect();
    if parts
        .windows(2)
        .any(|pair| pair[0] == ".git" && pair[1] == "modules")
    {
        return Some(GitEntry::Submodule);
    }
    Some(GitEntry::Marker(GitMarker::Elsewhere {
        git_dir: canonical_key(&git_dir),
    }))
}

fn canonical_key(path: &Path) -> Option<PathKey> {
    PathKey::from_canonical(&fs::canonicalize(path).ok()?)
}

fn skip_reason(name: &str, entry: &DirEntry, link: bool) -> Option<SkipReason> {
    if link {
        return Some(SkipReason::Link);
    }
    if name.starts_with('.') || has_hidden_attribute(entry) {
        return Some(SkipReason::Hidden);
    }
    match name.to_ascii_lowercase().as_str() {
        "node_modules" | "bower_components" | "jspm_packages" | "vendor" | "venv"
        | "__pycache__" | "site-packages" | "pods" => Some(SkipReason::Dependencies),
        "target" | "dist" | "build" | "out" | "bin" | "obj" | "coverage" | "deriveddata" => {
            Some(SkipReason::BuildOutput)
        }
        _ => None,
    }
}

#[cfg(windows)]
fn has_hidden_attribute(entry: &DirEntry) -> bool {
    use std::os::windows::fs::MetadataExt;
    // 不看系统属性。换过图标的目录可能带着它，在资源管理器里仍然看得见。
    const HIDDEN: u32 = 0x2;
    entry
        .metadata()
        .is_ok_and(|meta| meta.file_attributes() & HIDDEN != 0)
}

#[cfg(not(windows))]
fn has_hidden_attribute(_: &DirEntry) -> bool {
    false
}

fn points_to_dir(entry: &DirEntry) -> bool {
    fs::metadata(entry.path()).is_ok_and(|meta| meta.is_dir())
}

fn issue(rel: &str, error: &io::Error) -> Issue {
    let (code, message) = match error.kind() {
        io::ErrorKind::PermissionDenied => {
            (ErrorCode::AccessDenied, "没有读取权限，已跳过。".to_owned())
        }
        io::ErrorKind::NotFound => (ErrorCode::PathMissing, "扫描途中目录已消失。".to_owned()),
        _ => (ErrorCode::Internal, format!("读取失败：{error}")),
    };
    Issue {
        rel: rel.to_owned(),
        code,
        message,
    }
}

fn join(parent: &str, name: &str) -> String {
    if parent.is_empty() {
        name.to_owned()
    } else {
        format!("{parent}/{name}")
    }
}

/// 用固定数量的线程处理一批目录，结果顺序与输入一致。
fn parallel<T: Sync, R: Send>(
    items: &[T],
    workers: usize,
    work: impl Fn(&T) -> R + Sync,
) -> Vec<R> {
    let cursor = AtomicUsize::new(0);
    let results = Mutex::new(Vec::with_capacity(items.len()));
    std::thread::scope(|scope| {
        for _ in 0..workers.clamp(1, items.len().max(1)) {
            scope.spawn(|| {
                while let Some((index, item)) = {
                    let index = cursor.fetch_add(1, Ordering::Relaxed);
                    items.get(index).map(|item| (index, item))
                } {
                    let result = work(item);
                    results.lock().unwrap().push((index, result));
                }
            });
        }
    });
    let mut results = results.into_inner().unwrap();
    results.sort_unstable_by_key(|(index, _)| *index);
    results.into_iter().map(|(_, result)| result).collect()
}
