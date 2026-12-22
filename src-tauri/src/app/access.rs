//! Git 查询许可与目录复核。
//!
//! 所有读取仓库的用例都要先拿到 [`GitScope`]，它只在这里生成。未许可的项目因此不可能触发
//! 任何 Git 命令。

use std::path::PathBuf;

use serde::Serialize;
use ts_rs::TS;

use super::updates::Change;
use super::{App, blocking};
use crate::adapters::fs;
use crate::domain::catalog::{GitAccess, Project, Root};
use crate::domain::ids::{ProjectId, WorktreeId};
use crate::domain::location::PathKey;
use crate::domain::scan::Generation;
use crate::error::{AppError, AppResult, ErrorCode};

/// 证明目录属于已许可 Git 查询的项目，并且刚刚复核过位置。
pub(super) struct GitScope {
    pub dir: PathBuf,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AccessOutcome {
    /// 仓库最终归属的项目。许可的目录若是另一个项目的工作树，会归入那个项目。
    pub project_id: ProjectId,
    /// 许可已保存，但暂时读不到仓库时的原因。
    pub issue: Option<AppError>,
}

impl App {
    /// 许可或收回对某个项目的只读 Git 查询。与任务执行的授权互不影响。
    pub async fn set_git_access(
        &self,
        project: &ProjectId,
        allowed: bool,
    ) -> AppResult<AccessOutcome> {
        let access = if allowed {
            GitAccess::Allowed
        } else {
            GitAccess::Denied
        };
        self.store.set_git_access(project, access).await?;
        self.updates.publish(Change::Catalog);
        self.updates.publish(Change::Project {
            project_id: project.clone(),
        });
        if !allowed {
            return Ok(AccessOutcome {
                project_id: project.clone(),
                issue: None,
            });
        }
        // 重新许可等于用户确认了当前仓库，此时才允许改绑公共目录。
        match self
            .refresh_project_with(project, &Generation::first(), true)
            .await
        {
            Ok(project_id) => Ok(AccessOutcome {
                project_id,
                issue: None,
            }),
            Err(issue) => Ok(AccessOutcome {
                project_id: project.clone(),
                issue: Some(issue),
            }),
        }
    }

    /// 取得在某个工作树中查询的资格。不指定工作树时，使用第一个仍然存在的。
    pub(super) async fn git_scope(
        &self,
        project: &ProjectId,
        worktree: Option<&WorktreeId>,
    ) -> AppResult<GitScope> {
        let project = self.store.project(project).await?;
        require_git(&project)?;
        let roots = self.store.roots().await?;
        if let Some(id) = worktree {
            let worktree = self.store.worktree(id).await?;
            if worktree.project_id != project.id {
                return Err(AppError::new(
                    ErrorCode::OutOfScope,
                    "这个工作树不属于当前项目。",
                ));
            }
            let dir = verify_in_roots(&roots, &worktree.key).await?;
            return Ok(GitScope { dir });
        }
        // 主工作树可能暂时离线，此时换用同一仓库的其他工作树。裸仓库没有工作树，用登记目录。
        let mut keys = vec![project.key];
        for worktree in self.store.worktrees(&project.id).await? {
            keys.push(worktree.key);
        }
        let mut first_error = None;
        for key in keys {
            match verify_in_roots(&roots, &key).await {
                Ok(dir) => return Ok(GitScope { dir }),
                Err(error) => {
                    first_error.get_or_insert(error);
                }
            }
        }
        Err(first_error.expect("至少检查过登记目录"))
    }
}

pub(super) fn require_git(project: &Project) -> AppResult<()> {
    if project.git_access == GitAccess::Allowed {
        return Ok(());
    }
    Err(AppError::new(
        ErrorCode::GitNotAllowed,
        format!("还没有允许读取「{}」的 Git 状态。", project.name),
    ))
}

/// 找到包含该位置的最深一层工作区，并复核目录仍在原处。
pub(super) async fn verify_in_roots(roots: &[Root], key: &PathKey) -> AppResult<PathBuf> {
    let Some(root) = containing(roots, key) else {
        return Err(AppError::new(
            ErrorCode::OutOfScope,
            format!("该位置不在已添加的工作区内：{}", key.as_str()),
        ));
    };
    let (root, key) = (root.key.clone(), key.clone());
    blocking(move || fs::verify(&root, &key)).await
}

pub(super) fn containing<'a>(roots: &'a [Root], key: &PathKey) -> Option<&'a Root> {
    roots
        .iter()
        .filter(|root| root.key.contains(key))
        .max_by_key(|root| root.key.as_str().len())
}
