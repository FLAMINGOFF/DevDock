//! 核实仓库身份，并把工作树归到同一个仓库。

use std::path::Path;

use super::access::{containing, require_git, verify_in_roots};
use super::updates::Change;
use super::{App, blocking};
use crate::adapters::fs;
use crate::adapters::git::ListedWorktree;
use crate::adapters::sqlite::{FoundRepository, FoundWorktree};
use crate::domain::catalog::{Project, Root};
use crate::domain::ids::ProjectId;
use crate::domain::location::PathKey;
use crate::domain::scan::Generation;
use crate::error::{AppError, AppResult, ErrorCode};

/// Git 登记的一个工作树落在哪里。
enum Placement {
    Inside(FoundWorktree),
    /// 在授权根内，但目录暂时不存在或读不到。
    Unverified(PathKey),
    Outside(String),
}

impl App {
    /// 重新核对一个项目的仓库、工作树和资料候选。返回仓库最终归属的项目。
    pub async fn refresh_project(&self, project: &ProjectId) -> AppResult<ProjectId> {
        self.refresh_project_with(project, &Generation::first(), false)
            .await
    }

    pub(super) async fn refresh_project_with(
        &self,
        project: &ProjectId,
        generation: &Generation,
        rebind: bool,
    ) -> AppResult<ProjectId> {
        let project = self.store.project(project).await?;
        let owner = self.verify_repository(&project, generation, rebind).await?;
        let matched = self.match_siblings_of(&owner, generation).await;
        let _ = self.index_project(&owner).await;
        self.updates.publish(Change::Catalog);
        self.updates.publish(Change::Project {
            project_id: owner.clone(),
        });
        matched.map(|()| owner)
    }

    pub(super) async fn verify_repository(
        &self,
        project: &Project,
        generation: &Generation,
        rebind: bool,
    ) -> AppResult<ProjectId> {
        require_git(project)?;
        let roots = self.store.roots().await?;
        let dir = verify_in_roots(&roots, &project.key).await?;

        let checked_ms = self.clock.now_ms();
        let identity = self.git().identify(&dir).await?;
        if let Some(top) = identity.top_level {
            let top = blocking(move || fs::locate(&top)).await?;
            if !fs::same_place(&project.key, &top) {
                return Err(AppError::new(
                    ErrorCode::NotARepository,
                    "这个目录位于另一个仓库内部，请改为登记该仓库的顶层目录。",
                )
                .with("topLevel", top.as_str()));
            }
        }
        let common = identity.common_dir;
        let mut found = FoundRepository {
            common_dir: blocking(move || {
                std::fs::canonicalize(&common)
                    .ok()
                    .and_then(|real| PathKey::from_canonical(&real))
                    .ok_or_else(|| {
                        AppError::new(ErrorCode::NotARepository, "找不到公共 Git 目录。")
                    })
            })
            .await?,
            worktrees: Vec::new(),
            unverified: Vec::new(),
        };
        let listed = self.git().worktrees(&dir).await?;
        let placed = blocking(move || {
            Ok::<_, AppError>(
                listed
                    .into_iter()
                    .filter(|item| !item.bare)
                    .map(|item| place(&roots, item))
                    .collect::<Vec<_>>(),
            )
        })
        .await?;
        let mut outside = Vec::new();
        for item in placed {
            match item {
                Placement::Inside(worktree) => found.worktrees.push(worktree),
                Placement::Unverified(key) => found.unverified.push(key),
                Placement::Outside(path) => outside.push(path),
            }
        }
        let outcome = self
            .store
            .scan_writer(generation.clone())
            .apply_repository(&project.id, found, rebind, checked_ms)
            .await?;
        let mut session = self.session.lock().unwrap();
        session.outside.insert(outcome.project_id.clone(), outside);
        Ok(outcome.project_id)
    }
}

fn place(roots: &[Root], item: ListedWorktree) -> Placement {
    let written = PathKey::from_canonical(&item.path);
    // 先只比较文字。明显在工作区之外的位置不去访问磁盘。
    let maybe_inside = written
        .as_ref()
        .is_some_and(|key| roots.iter().any(|root| lexically_inside(root, key)));
    let (Some(written), true) = (written, maybe_inside) else {
        return Placement::Outside(item.path.to_string_lossy().into_owned());
    };
    match fs::locate(&item.path) {
        Ok(key) => match containing(roots, &key) {
            Some(root) => Placement::Inside(FoundWorktree {
                display_path: display_under(root, &key),
                key,
                branch: item.branch,
                head: item.head,
            }),
            None => Placement::Outside(item.path.to_string_lossy().into_owned()),
        },
        Err(_) => Placement::Unverified(written),
    }
}

fn lexically_inside(root: &Root, key: &PathKey) -> bool {
    let shown = PathKey::from_canonical(Path::new(&root.display_path));
    [Some(&root.key), shown.as_ref()]
        .into_iter()
        .flatten()
        .any(|base| {
            base.contains(key)
                || (cfg!(windows) && base.to_lowercase().contains(&key.to_lowercase()))
        })
}

/// 用户选择根时的写法接上相对路径，界面上看到的位置与他熟悉的一致。
pub(super) fn display_under(root: &Root, key: &PathKey) -> String {
    match root.key.relative(key) {
        Some(rel) if !rel.is_empty() => {
            let mut path = Path::new(&root.display_path).to_path_buf();
            path.extend(rel.split('/'));
            path.to_string_lossy().into_owned()
        }
        Some(_) => root.display_path.clone(),
        None => key.as_str().to_owned(),
    }
}
