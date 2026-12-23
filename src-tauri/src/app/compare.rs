//! 版本比较与本地改动。两者始终分开呈现，不合并。

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::App;
use super::access::GitScope;
use super::updates::Change;
use crate::adapters::git::{
    ChangeKind, CommitInfo, FileChange, LineCount, LocalSide, StatusEntry, WorktreeStatus,
};
use crate::domain::ids::{MaterialId, ProjectId, WorktreeId};
use crate::domain::material::Resolution;
use crate::domain::oid::{HexPrefix, Oid};
use crate::error::{AppError, AppResult, ErrorCode};

/// 一页最多返回的文件数。
const PAGE: usize = 200;
/// 本地改动最多列出的文件数，汇总数字不受影响。
const MAX_LOCAL_FILES: usize = 2_000;
const MAX_HISTORY: usize = 2_000;
/// 翻页时复用最近几次比较的结果。两端都是固定的提交，因此结果不会过期。
const CACHED: usize = 8;

/// 比较的一端。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Revision {
    Commit {
        oid: Oid,
    },
    /// 工作树当前的 HEAD。
    Worktree {
        worktree_id: WorktreeId,
    },
    /// 资料关联的提交。
    Material {
        material_id: MaterialId,
    },
}

/// 两个已提交快照的差异。`from` 和 `to` 是固定下来的提交，翻页时应传回它们。
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Comparison {
    pub from: CommitInfo,
    pub to: CommitInfo,
    /// `to` 独有的提交数。
    pub ahead: u64,
    /// `from` 独有的提交数。
    pub behind: u64,
    pub totals: DiffTotals,
    pub files: Vec<FileChange>,
    /// 下一页的起点。为空表示已经列完。
    pub next: Option<usize>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DiffTotals {
    pub files: usize,
    pub added: u64,
    pub deleted: u64,
    /// 没有行数统计的二进制文件。
    pub binary: usize,
}

/// 用户输入的短号在本地对应哪些提交。
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RevisionMatches {
    pub resolution: Resolution,
    pub commits: Vec<CommitInfo>,
}

/// 某个工作树尚未提交的改动。
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LocalChanges {
    pub worktree_id: WorktreeId,
    pub head: Option<Oid>,
    pub branch: Option<String>,
    pub checked_ms: i64,
    pub summary: LocalSummary,
    pub files: Vec<LocalFile>,
    /// 条目太多，只列出了前一部分。
    pub truncated: bool,
}

/// 同一个文件可以同时出现在暂存、未暂存和未跟踪里，`files` 按路径去重。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LocalSummary {
    pub files: usize,
    pub staged: usize,
    pub unstaged: usize,
    pub untracked: usize,
    pub conflicted: usize,
    /// 没有逐个列出文件的未跟踪目录。里面有多少文件不清楚，所以不计入前面各项。
    pub untracked_folders: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LocalFile {
    pub path: String,
    pub old_path: Option<String>,
    pub staged: Option<LocalChange>,
    pub unstaged: Option<LocalChange>,
    pub untracked: bool,
    pub conflicted: bool,
    /// 这是一个目录，里面的文件没有逐个列出。
    pub folder: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LocalChange {
    pub kind: ChangeKind,
    /// 二进制文件或仅权限变化时为空。
    pub lines: Option<LineCount>,
}

#[derive(Default)]
pub(super) struct DiffCache(VecDeque<(DiffKey, Arc<Diff>)>);

type DiffKey = (ProjectId, Oid, Oid);

pub(super) struct Diff {
    pub files: Vec<FileChange>,
    pub totals: DiffTotals,
    pub ahead: u64,
    pub behind: u64,
}

impl DiffCache {
    fn get(&self, key: &DiffKey) -> Option<Arc<Diff>> {
        let (_, diff) = self.0.iter().find(|(known, _)| known == key)?;
        Some(Arc::clone(diff))
    }

    fn put(&mut self, key: DiffKey, diff: Arc<Diff>) {
        if self.0.len() >= CACHED {
            self.0.pop_front();
        }
        self.0.push_back((key, diff));
    }
}

impl App {
    /// 比较两个已提交的快照。不涉及任何工作树里的本地改动。
    pub async fn compare_revisions(
        &self,
        project: &ProjectId,
        from: &Revision,
        to: &Revision,
        offset: usize,
    ) -> AppResult<Comparison> {
        let scope = self.git_scope(project, None).await?;
        let from = self.fixed(project, from).await?;
        let to = self.fixed(project, to).await?;
        let known = self
            .git()
            .commits(&scope.dir, &[from.clone(), to.clone()])
            .await?;
        let info = |oid: &Oid| {
            known
                .iter()
                .find(|commit| &commit.oid == oid)
                .cloned()
                .ok_or_else(|| {
                    AppError::new(ErrorCode::UnknownRev, "本地仓库里没有这个提交，无法比较。")
                        .with("oid", oid.as_str())
                })
        };
        let (from, to) = (info(&from)?, info(&to)?);
        let diff = self.diff(project, &scope, &from.oid, &to.oid).await?;
        let end = (offset + PAGE).min(diff.files.len());
        Ok(Comparison {
            ahead: diff.ahead,
            behind: diff.behind,
            totals: diff.totals,
            files: diff.files[offset.min(end)..end].to_vec(),
            next: (end < diff.files.len()).then_some(end),
            from,
            to,
        })
    }

    pub(super) async fn diff(
        &self,
        project: &ProjectId,
        scope: &GitScope,
        from: &Oid,
        to: &Oid,
    ) -> AppResult<Arc<Diff>> {
        let key = (project.clone(), from.clone(), to.clone());
        if let Some(diff) = self.session.lock().unwrap().diffs.get(&key) {
            return Ok(diff);
        }
        let (files, (behind, ahead)) = if from == to {
            (Vec::new(), (0, 0))
        } else {
            (
                self.git().diff_commits(&scope.dir, from, to).await?,
                self.git().divergence(&scope.dir, from, to).await?,
            )
        };
        let mut totals = DiffTotals {
            files: files.len(),
            ..DiffTotals::default()
        };
        for file in &files {
            match file.lines {
                Some(lines) => {
                    totals.added += lines.added;
                    totals.deleted += lines.deleted;
                }
                None => totals.binary += 1,
            }
        }
        let diff = Arc::new(Diff {
            files,
            totals,
            ahead,
            behind,
        });
        let mut session = self.session.lock().unwrap();
        session.diffs.put(key, Arc::clone(&diff));
        Ok(diff)
    }

    /// 把比较的一端固定成完整的提交编号。
    async fn fixed(&self, project: &ProjectId, revision: &Revision) -> AppResult<Oid> {
        match revision {
            Revision::Commit { oid } => Ok(oid.clone()),
            Revision::Worktree { worktree_id } => {
                let scope = self.git_scope(project, Some(worktree_id)).await?;
                self.git()
                    .head(&scope.dir)
                    .await?
                    .ok_or_else(|| AppError::new(ErrorCode::NoCommits, "这个工作树还没有提交。"))
            }
            Revision::Material { material_id } => {
                let link = self.store.link(project, material_id).await?;
                link.oid.ok_or_else(|| {
                    AppError::new(
                        ErrorCode::UnknownRev,
                        "这份资料还没有对应的提交，请先为它选择版本。",
                    )
                })
            }
        }
    }

    /// 从某个工作树的 HEAD 往前列出提交，供选择版本。
    pub async fn history(
        &self,
        project: &ProjectId,
        worktree: Option<&WorktreeId>,
        limit: usize,
    ) -> AppResult<Vec<CommitInfo>> {
        let scope = self.git_scope(project, worktree).await?;
        let git = self.git();
        match git.head(&scope.dir).await? {
            Some(head) => Ok(git
                .history(&scope.dir, &head, limit.clamp(1, MAX_HISTORY))
                .await?),
            None => Ok(Vec::new()),
        }
    }

    /// 解析用户输入的提交编号。有歧义时返回全部可能的提交，不自动选择。
    pub async fn resolve_revision(
        &self,
        project: &ProjectId,
        text: &str,
    ) -> AppResult<RevisionMatches> {
        let prefix = HexPrefix::parse(text.trim())
            .ok_or_else(|| AppError::invalid("请输入提交编号的前 4 位或更多，只含 0–9 和 a–f。"))?;
        let scope = self.git_scope(project, None).await?;
        let resolution = self.resolve_prefix(&scope.dir, &prefix).await?;
        Ok(RevisionMatches {
            commits: self
                .git()
                .commits(&scope.dir, &resolution.candidates())
                .await?,
            resolution,
        })
    }

    /// 只统计工作树的改动数量。
    pub async fn worktree_status(
        &self,
        project: &ProjectId,
        worktree: &WorktreeId,
    ) -> AppResult<LocalChanges> {
        let scope = self.git_scope(project, Some(worktree)).await?;
        let (status, checked_ms) = self.checked_status(project, worktree, &scope).await?;
        Ok(local_changes(worktree, status, checked_ms, None))
    }

    /// 分别比较 HEAD 与暂存区、暂存区与工作区，并列出未跟踪文件的路径。
    pub async fn local_changes(
        &self,
        project: &ProjectId,
        worktree: &WorktreeId,
    ) -> AppResult<LocalChanges> {
        let scope = self.git_scope(project, Some(worktree)).await?;
        let (status, checked_ms) = self.checked_status(project, worktree, &scope).await?;
        let has = |side: fn(&StatusEntry) -> bool| status.files.iter().any(side);
        let mut lines = LineCounts::default();
        if has(|file| file.staged.is_some()) {
            lines.staged = line_counts(self.git().diff_local(&scope.dir, LocalSide::Staged).await?);
        }
        if has(|file| file.unstaged.is_some()) {
            lines.unstaged = line_counts(
                self.git()
                    .diff_local(&scope.dir, LocalSide::Unstaged)
                    .await?,
            );
        }
        Ok(local_changes(worktree, status, checked_ms, Some(&lines)))
    }

    /// 读取状态，并顺便更新记录中的分支与 HEAD。
    async fn checked_status(
        &self,
        project: &ProjectId,
        worktree: &WorktreeId,
        scope: &GitScope,
    ) -> AppResult<(WorktreeStatus, i64)> {
        let (reading, checked_ms) = (self.readings.begin(), self.clock.now_ms());
        let status = self.git().status(&scope.dir).await?;
        let before = self.store.worktree(worktree).await?;
        self.store
            .refresh_worktree(
                worktree,
                status.branch.clone(),
                status.head.clone(),
                checked_ms,
                &reading,
            )
            .await?;
        if (&before.head, &before.branch) != (&status.head, &status.branch) {
            self.updates.publish(Change::Catalog);
            self.updates.publish(Change::Project {
                project_id: project.clone(),
            });
        }
        Ok((status, checked_ms))
    }
}

#[derive(Default)]
struct LineCounts {
    staged: HashMap<String, LineCount>,
    unstaged: HashMap<String, LineCount>,
}

/// 文件清单以 status 为准，numstat 只补充行数。`lines` 为空时只给出汇总。
fn local_changes(
    worktree: &WorktreeId,
    status: WorktreeStatus,
    checked_ms: i64,
    lines: Option<&LineCounts>,
) -> LocalChanges {
    let mut summary = LocalSummary::default();
    let total = status.files.len();
    for file in &status.files {
        if file.is_folder() {
            summary.untracked_folders += 1;
            continue;
        }
        summary.files += 1;
        summary.staged += usize::from(file.staged.is_some());
        summary.unstaged += usize::from(file.unstaged.is_some());
        summary.untracked += usize::from(file.untracked);
        summary.conflicted += usize::from(file.conflicted);
    }
    let files = lines.map_or_else(Vec::new, |lines| {
        let change = |kind: Option<ChangeKind>, lines: &HashMap<String, LineCount>, path: &str| {
            kind.map(|kind| LocalChange {
                kind,
                lines: lines.get(path).copied(),
            })
        };
        status
            .files
            .into_iter()
            .take(MAX_LOCAL_FILES)
            .map(|file| LocalFile {
                folder: file.is_folder(),
                staged: change(file.staged, &lines.staged, &file.path),
                unstaged: change(file.unstaged, &lines.unstaged, &file.path),
                path: file.path,
                old_path: file.old_path,
                untracked: file.untracked,
                conflicted: file.conflicted,
            })
            .collect()
    });
    LocalChanges {
        worktree_id: worktree.clone(),
        head: status.head,
        branch: status.branch,
        checked_ms,
        truncated: files.len() < total,
        summary,
        files,
    }
}

fn line_counts(changes: Vec<FileChange>) -> HashMap<String, LineCount> {
    changes
        .into_iter()
        .filter_map(|change| Some((change.path, change.lines?)))
        .collect()
}
