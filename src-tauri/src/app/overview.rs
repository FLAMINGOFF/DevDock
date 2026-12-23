//! 首页快照。只读数据库和内存，不访问磁盘，因此启动后可以立即显示上次的索引。

use std::collections::HashSet;

use serde::Serialize;
use ts_rs::TS;

use super::App;
use super::scan::MissingKind;
use crate::domain::catalog::{Bookmark, Catalog, GitAccess, Project, Root};
use crate::domain::fingerprint::Fingerprint;
use crate::domain::ids::{BookmarkId, MaterialId, ProjectId, RootId, TaskId, WorktreeId};
use crate::domain::location::PathKey;
use crate::domain::marker::Marker;
use crate::domain::oid::Oid;
use crate::error::AppResult;

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Overview {
    /// 生成快照时的变化序号。
    pub seq: u64,
    pub roots: Vec<RootView>,
    pub projects: Vec<ProjectCard>,
    pub bookmarks: Vec<BookmarkView>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RootView {
    pub id: RootId,
    pub path: String,
    /// 最近一次完整扫描的时间。
    pub scanned_ms: Option<i64>,
    pub scanning: bool,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ProjectCard {
    pub id: ProjectId,
    pub root_id: RootId,
    pub name: String,
    /// 磁盘上的目录名。
    pub folder: String,
    /// 相对工作区的位置，工作区自身为空串。
    pub rel: String,
    pub path: String,
    pub markers: Vec<Marker>,
    pub git_access: GitAccess,
    pub pinned: bool,
    pub hidden: bool,
    pub last_opened_ms: Option<i64>,
    /// 在工作区里的工作树有几个。
    pub worktrees: usize,
    /// 上次核对时主工作树的分支与提交。
    pub branch: Option<String>,
    pub head: Option<Oid>,
    /// 最近一轮扫描确认目录已不在原处。
    pub missing: bool,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct BookmarkView {
    pub id: BookmarkId,
    pub project_id: ProjectId,
    pub worktree_id: Option<WorktreeId>,
    /// 保存时的工作目录。
    pub directory: String,
    pub material_id: Option<MaterialId>,
    /// 保存时的资料目录名。
    pub material: Option<String>,
    pub file: Option<String>,
    pub task_id: Option<TaskId>,
    /// 任务现在的名称。
    pub task: Option<String>,
    pub head: Option<Oid>,
    pub note: String,
    pub saved_ms: i64,
    /// 这一版内容的指纹，更新时原样传回。
    pub seen: Fingerprint,
}

impl App {
    pub async fn overview(&self) -> AppResult<Overview> {
        let seq = self.updates.seq();
        let catalog = self.store.catalog().await?;
        let missing = self.missing_projects(&catalog);
        Ok(Overview {
            seq,
            roots: catalog
                .roots
                .iter()
                .map(|root| self.root_view(root))
                .collect(),
            projects: catalog
                .projects
                .iter()
                .map(|project| card(&catalog, project, missing.contains(&project.id)))
                .collect(),
            bookmarks: catalog
                .bookmarks
                .iter()
                .map(|item| bookmark_view(&catalog, item))
                .collect(),
        })
    }

    pub(super) fn root_view(&self, root: &Root) -> RootView {
        RootView {
            id: root.id.clone(),
            path: root.display_path.clone(),
            scanned_ms: root.scanned_ms,
            scanning: self.scans.is_running(&root.id),
        }
    }

    fn missing_projects(&self, catalog: &Catalog) -> HashSet<ProjectId> {
        let session = self.session.lock().unwrap();
        session
            .reports
            .values()
            .flat_map(|report| &report.missing)
            .filter(|item| item.kind == MissingKind::Project && item.is_registered(catalog))
            .map(|item| item.project_id.clone())
            .collect()
    }
}

pub(super) fn card(catalog: &Catalog, project: &Project, missing: bool) -> ProjectCard {
    let worktrees = catalog.worktrees_of(&project.id);
    let mut worktrees = worktrees
        .filter(|tree| catalog.covers(&tree.key))
        .peekable();
    let main = worktrees
        .peek()
        .map(|tree| (tree.branch.clone(), tree.head.clone()));
    let (branch, head) = main.unwrap_or_default();
    ProjectCard {
        id: project.id.clone(),
        root_id: project.root_id.clone(),
        name: project.name.clone(),
        folder: project.key.name().to_owned(),
        rel: catalog
            .root(&project.root_id)
            .and_then(|root| root.key.relative(&project.key))
            .unwrap_or_else(|| project.key.name().to_owned()),
        path: project.display_path.clone(),
        markers: project.markers.clone(),
        git_access: project.git_access,
        pinned: project.pinned,
        hidden: project.hidden,
        last_opened_ms: project.last_opened_ms,
        worktrees: worktrees.count(),
        branch,
        head,
        missing,
    }
}

pub(super) fn bookmark_view(catalog: &Catalog, item: &Bookmark) -> BookmarkView {
    let material = item.material.as_ref();
    let task = item.task.as_ref().and_then(|task| catalog.task(&task.id));
    BookmarkView {
        id: item.id.clone(),
        project_id: item.project_id.clone(),
        worktree_id: item.worktree_id.clone(),
        directory: item.cwd_display_path.clone(),
        material_id: material.map(|material| material.id.clone()),
        material: material.map(|material| {
            PathKey::from_stored(material.display_path.clone())
                .name()
                .to_owned()
        }),
        file: material.and_then(|material| material.relpath.clone()),
        task_id: task.map(|task| task.id.clone()),
        task: task.map(|task| task.name.clone()),
        head: item.head.clone(),
        note: item.note.clone(),
        saved_ms: item.saved_ms,
        seen: Fingerprint::of(item),
    }
}
