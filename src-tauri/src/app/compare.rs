//! 版本比较与本地改动。两者始终分开呈现，不合并。

use std::collections::HashMap;

use serde::Serialize;

use super::App;
use crate::adapters::git::{ChangeKind, FileChange, LineCount, LocalSide};
use crate::domain::ids::{ProjectId, WorktreeId};
use crate::domain::oid::Oid;
use crate::error::{AppError, AppResult, ErrorCode};

/// 某个工作树尚未提交的改动。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalChanges {
    pub worktree_id: WorktreeId,
    pub head: Option<Oid>,
    pub branch: Option<String>,
    pub checked_ms: i64,
    pub summary: LocalSummary,
    pub files: Vec<LocalFile>,
}

/// 同一个文件可以同时出现在暂存与未暂存里，`files` 按路径去重。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalSummary {
    pub files: usize,
    pub staged: usize,
    pub unstaged: usize,
    pub untracked: usize,
    pub conflicted: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalFile {
    pub path: String,
    pub old_path: Option<String>,
    pub staged: Option<LocalChange>,
    pub unstaged: Option<LocalChange>,
    pub untracked: bool,
    pub conflicted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalChange {
    pub kind: ChangeKind,
    /// 二进制文件或仅权限变化时为空。
    pub lines: Option<LineCount>,
}

impl App {
    /// 比较两个已提交的快照。不涉及任何工作树里的本地改动。
    pub async fn compare_commits(
        &self,
        project: &ProjectId,
        from: &Oid,
        to: &Oid,
    ) -> AppResult<Vec<FileChange>> {
        let scope = self.git_scope(project, None).await?;
        let known = self
            .git
            .commits(&scope.dir, &[from.clone(), to.clone()])
            .await?;
        for oid in [from, to] {
            if !known.iter().any(|commit| &commit.oid == oid) {
                return Err(AppError::new(
                    ErrorCode::UnknownRev,
                    "本地仓库里没有这个提交，无法比较。",
                )
                .with("oid", oid.as_str()));
            }
        }
        if from == to {
            return Ok(Vec::new());
        }
        Ok(self.git.diff_commits(&scope.dir, from, to).await?)
    }

    /// 分别比较 HEAD 与暂存区、暂存区与工作区，并列出未跟踪文件的路径。
    pub async fn local_changes(
        &self,
        project: &ProjectId,
        worktree: &WorktreeId,
    ) -> AppResult<LocalChanges> {
        let scope = self.git_scope(project, Some(worktree)).await?;
        let checked_ms = self.clock.now_ms();
        let status = self.git.status(&scope.dir).await?;
        self.store
            .refresh_worktree(
                worktree,
                status.branch.clone(),
                status.head.clone(),
                checked_ms,
            )
            .await?;

        let has =
            |side: fn(&crate::adapters::git::StatusEntry) -> bool| status.files.iter().any(side);
        let staged = if has(|file| file.staged.is_some()) {
            self.git.diff_local(&scope.dir, LocalSide::Staged).await?
        } else {
            Vec::new()
        };
        let unstaged = if has(|file| file.unstaged.is_some()) {
            self.git.diff_local(&scope.dir, LocalSide::Unstaged).await?
        } else {
            Vec::new()
        };
        let staged = line_counts(staged);
        let unstaged = line_counts(unstaged);

        // 文件清单以 status 为准，numstat 只补充行数。
        let mut summary = LocalSummary::default();
        let files = status
            .files
            .into_iter()
            .map(|file| {
                summary.files += 1;
                summary.staged += usize::from(file.staged.is_some());
                summary.unstaged += usize::from(file.unstaged.is_some());
                summary.untracked += usize::from(file.untracked);
                summary.conflicted += usize::from(file.conflicted);
                let change = |kind: Option<ChangeKind>, lines: &HashMap<String, LineCount>| {
                    kind.map(|kind| LocalChange {
                        kind,
                        lines: lines.get(&file.path).copied(),
                    })
                };
                LocalFile {
                    staged: change(file.staged, &staged),
                    unstaged: change(file.unstaged, &unstaged),
                    path: file.path,
                    old_path: file.old_path,
                    untracked: file.untracked,
                    conflicted: file.conflicted,
                }
            })
            .collect();
        Ok(LocalChanges {
            worktree_id: worktree.clone(),
            head: status.head,
            branch: status.branch,
            checked_ms,
            summary,
            files,
        })
    }
}

fn line_counts(changes: Vec<FileChange>) -> HashMap<String, LineCount> {
    changes
        .into_iter()
        .filter_map(|change| Some((change.path, change.lines?)))
        .collect()
}
