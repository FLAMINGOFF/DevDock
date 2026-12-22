//! 核实仓库身份，并把工作树归到同一个仓库。

use std::path::Path;

use super::access::{containing, require_git, verify_in_roots};
use super::updates::Change;
use super::{App, blocking};
use crate::adapters::fs::{self, discover};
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
    /// 目录已经换成别的内容，只是 Git 的登记还没有清理。
    Replaced,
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
        let catalog = self.store.catalog().await?;
        if let Some(known) = catalog.project(project) {
            let places = catalog.places_of(project).cloned().collect();
            self.follow_case(&known.key, places).await?;
        }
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
        let bare = identity.top_level.is_none();
        if let Some(top) = identity.top_level {
            let top = blocking(move || fs::locate(&top)).await?;
            if !project.key.same_place(&top) {
                return Err(AppError::new(
                    ErrorCode::NotARepository,
                    "这个目录位于另一个仓库内部，请改为登记该仓库的顶层目录。",
                )
                .with("topLevel", top.as_str()));
            }
        }
        let common = identity.common_dir;
        let common = blocking(move || {
            std::fs::canonicalize(&common)
                .ok()
                .and_then(|real| PathKey::from_canonical(&real))
                .ok_or_else(|| AppError::new(ErrorCode::NotARepository, "找不到公共 Git 目录。"))
        })
        .await?;
        let mut listed = self.git().worktrees(&dir).await?;
        listed.retain(|item| !item.bare);
        // 数据放在别处的仓库（`--separate-git-dir`）没有记下主工作树的位置，Git 列出的是数据目录。
        let is_data = |item: &ListedWorktree| {
            PathKey::from_canonical(&item.path).is_some_and(|key| common.same_place(&key))
        };
        let main = listed
            .iter()
            .position(is_data)
            .map(|index| listed.remove(index));

        let mut found = FoundRepository {
            common_dir: common.clone(),
            worktrees: Vec::new(),
            unverified: Vec::new(),
        };
        let mut outside = Vec::new();
        let places = roots.clone();
        let placed = blocking(move || {
            let place = |item| place(&places, &common, item);
            Ok::<_, AppError>(listed.into_iter().map(place).collect::<Vec<_>>())
        })
        .await?;
        for item in placed {
            match item {
                Placement::Inside(worktree) => found.worktrees.push(worktree),
                Placement::Unverified(key) => found.unverified.push(key),
                Placement::Replaced => {}
                Placement::Outside(path) => outside.push(path),
            }
        }
        let listed_here = found.worktrees.iter().any(|tree| tree.key == project.key);
        if let Some(main) = main.filter(|_| !bare && !listed_here)
            && let Some(root) = containing(&roots, &project.key)
        {
            found.worktrees.push(FoundWorktree {
                display_path: display_under(root, &project.key),
                key: project.key.clone(),
                branch: main.branch,
                head: main.head,
            });
        }
        let outcome = self
            .store
            .scan_writer(generation.clone())
            .apply_repository(&project.id, found, rebind, checked_ms)
            .await?;
        let mut session = self.session.lock().unwrap();
        session.outside.insert(outcome.project_id.clone(), outside);
        session
            .held
            .insert(outcome.project_id.clone(), outcome.held);
        Ok(outcome.project_id)
    }
}

fn place(roots: &[Root], common: &PathKey, item: ListedWorktree) -> Placement {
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
            Some(_) if discover::membership(&key).excludes(common) => Placement::Replaced,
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
