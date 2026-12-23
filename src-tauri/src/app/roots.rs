//! 工作区的添加与移除，以及把用户选中的目录换算成「工作区 + 相对路径」。

use std::io;
use std::path::{Component, Path};

use serde::Serialize;
use ts_rs::TS;

use super::repository::display_under;
use super::updates::Change;
use super::{App, blocking};
use crate::adapters::fs;
use crate::adapters::fs::discover::{describe, membership};
use crate::adapters::sqlite::NewProject;
use crate::domain::catalog::{Project, Root, containing};
use crate::domain::fingerprint::Fingerprint;
use crate::domain::ids::RootId;
use crate::domain::location::PathKey;
use crate::error::{AppError, AppResult, ErrorCode};

/// 工作区内的一个目录。界面之后只用 `rootId` 和 `rel` 指代它。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Place {
    pub root_id: RootId,
    /// 相对工作区的位置，`/` 分隔。工作区自身为空串。
    pub rel: String,
    pub path: String,
}

/// 移除工作区会一并删除的记录数量，确认前展示。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RootUsage {
    pub projects: usize,
    pub bookmarks: usize,
    pub tasks: usize,
    /// 用户确认、忽略或手工添加过的资料关联，包括其他工作区的项目引用这里资料的那些。
    pub reviews: usize,
    /// 其他工作区的书签里，会保留下来、但不再带着资料和文件的。
    pub detached_bookmarks: usize,
}

/// 移除工作区之前给用户看的内容。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RemovalPreview {
    #[serde(flatten)]
    pub usage: RootUsage,
    /// 这份清单的指纹，确认时原样传回。
    pub seen: Fingerprint,
}

impl App {
    /// 登记用户在系统对话框中选定的目录。
    pub async fn add_root(&self, dir: &Path) -> AppResult<Root> {
        let picked = dir.to_path_buf();
        let key = blocking(move || fs::locate(&picked)).await?;
        let known = self.store.roots().await?.into_iter().map(|root| root.key);
        let same = known.filter(|known| known.same_place(&key)).collect();
        self.follow_case(&key, same).await?;
        let display = dir.to_string_lossy();
        let root = self.store.add_root(&key, &display).await?;
        self.updates.publish(Change::Catalog);
        Ok(root)
    }

    /// 换算用户选中的目录。不在任何工作区内时拒绝。
    pub async fn place(&self, dir: &Path) -> AppResult<Place> {
        let picked = dir.to_path_buf();
        let key = blocking(move || fs::locate(&picked)).await?;
        let roots = self.store.roots().await?;
        let root = containing(&roots, &key).ok_or_else(|| {
            AppError::new(
                ErrorCode::OutOfScope,
                "这个目录不在已添加的工作区内。请先添加它所在的工作区。",
            )
        })?;
        Ok(Place {
            root_id: root.id.clone(),
            rel: root.key.relative(&key).unwrap_or_default(),
            path: display_under(root, &key),
        })
    }

    /// 还原界面传回的位置，并复核它确实在工作区内、没有经过链接。
    pub(super) async fn locate_place(
        &self,
        root: &RootId,
        rel: &str,
    ) -> AppResult<(Root, PathKey)> {
        let root = self.store.root(root).await?;
        let plain = Path::new(rel)
            .components()
            .all(|part| matches!(part, Component::Normal(_)));
        if !plain {
            return Err(AppError::invalid("请选择工作区内的目录。"));
        }
        let key = rel
            .split('/')
            .filter(|part| !part.is_empty())
            .fold(root.key.clone(), |key, name| key.child(name));
        let (base, target) = (root.key.clone(), key.clone());
        blocking(move || fs::verify(&base, &target)).await?;
        Ok((root, key))
    }

    /// 手工登记工作区内的一个普通目录。已移除的项目会重新出现在列表里。
    pub async fn register_folder(&self, root: &RootId, rel: &str) -> AppResult<Project> {
        let (root, key) = self.locate_place(root, rel).await?;
        let (target, limits) = (key.clone(), self.limits.clone());
        let reading = self.readings.begin();
        let (markers, membership) = blocking(move || {
            Ok::<_, io::Error>((describe(&target, &limits)?, membership(&target)))
        })
        .await?;
        let project = NewProject {
            display_path: display_under(&root, &key),
            key,
            markers,
            membership,
        };
        let project = self
            .store
            .register_project(&root.id, project, &reading)
            .await?;
        self.updates.publish(Change::Catalog);
        Ok(project)
    }

    /// 移除工作区会带走哪些记录。
    pub async fn preview_removal(&self, root: &RootId) -> AppResult<RemovalPreview> {
        let catalog = self.store.catalog().await?;
        if catalog.root(root).is_none() {
            return Err(AppError::not_found("工作区"));
        }
        let removal = catalog.removal(root);
        let losses = catalog.losses(&removal);
        Ok(RemovalPreview {
            usage: RootUsage {
                projects: losses.projects.len(),
                bookmarks: losses.bookmarks.len(),
                tasks: losses.tasks.len(),
                reviews: losses.reviews.len(),
                detached_bookmarks: losses.detached.len(),
            },
            seen: Fingerprint::of(&losses),
        })
    }

    pub async fn root_usage(&self, root: &RootId) -> AppResult<RootUsage> {
        Ok(self.preview_removal(root).await?.usage)
    }

    /// 从列表移除工作区。只删除 DevDock 的记录，磁盘文件不变。
    ///
    /// `seen` 来自用户确认的那份预览。清单在那之后变过时什么也不删，要求核对新的清单。
    pub async fn confirm_removal(&self, root: &RootId, seen: Fingerprint) -> AppResult<()> {
        self.save_ends().await?;
        // 用户已经决定移除，扫描没有必要继续。清单也不会再因为它变化。
        self.scans.cancel(root);
        self.store.remove_root(root, seen).await?;
        self.session.lock().unwrap().reports.remove(root);
        self.updates.publish(Change::Catalog);
        Ok(())
    }

    /// 不经过界面确认，按此刻的清单移除工作区。
    pub async fn remove_root(&self, root: &RootId) -> AppResult<()> {
        let preview = self.preview_removal(root).await?;
        self.confirm_removal(root, preview.seen).await
    }
}
