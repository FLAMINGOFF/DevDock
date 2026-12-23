//! 单个项目的快照：工作树、资料，以及普通目录的文件清单。

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use serde::Serialize;
use ts_rs::TS;

use super::folders::FolderState;
use super::overview::{ProjectCard, card};
use super::updates::Change;
use super::{App, blocking};
use crate::adapters::fs::listing::{FolderEntry, Listing, MAX_ENTRIES, first_level};
use crate::adapters::fs::{self, Presence};
use crate::adapters::git::CommitInfo;
use crate::adapters::sqlite::{HeldWorktree, ProjectEdit};
use crate::domain::catalog::{Catalog, GitAccess, MaterialLink, Project, Root, containing};
use crate::domain::ids::{MaterialId, ProjectId, WorktreeId};
use crate::domain::location::PathKey;
use crate::domain::material::{LinkState, parse_folder_name, report_title};
use crate::domain::oid::Oid;
use crate::error::{AppError, AppResult};

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ProjectView {
    pub seq: u64,
    pub project: ProjectCard,
    pub presence: Presence,
    /// 在工作区里的工作树，可以选中、比较和运行任务。
    pub worktrees: Vec<WorktreeView>,
    /// 位于所有工作区之外的工作树，每个只列一次，只显示位置。
    pub outside: Vec<String>,
    /// `outside` 里还留着记录的那些。绑定着它的任务和书签都在，重新添加它所在的目录之后可以接着用。
    pub retained: Vec<RetainedWorktree>,
    /// 属于这个仓库、但仍登记在其他项目里的工作树。
    pub held: Vec<HeldWorktree>,
    pub materials: Vec<MaterialView>,
    /// 工作树和资料引用到的提交。本地缺失的不会出现。
    pub commits: Vec<CommitInfo>,
    /// 普通目录第一层的内容。仓库项目不列。
    pub entries: Vec<FolderEntry>,
    pub entries_truncated: bool,
    /// 暂时读不到仓库的原因。书签、资料等其余内容不受影响。
    pub issue: Option<AppError>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeView {
    pub id: WorktreeId,
    pub name: String,
    pub path: String,
    /// 与项目目录相同的主工作树。
    pub main: bool,
    pub branch: Option<String>,
    pub head: Option<Oid>,
    /// 分支与提交的核对时间。
    pub checked_ms: i64,
    pub presence: Presence,
}

/// 所在的工作区已经移除，但记录还在的工作树。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RetainedWorktree {
    pub id: WorktreeId,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MaterialView {
    pub id: MaterialId,
    pub folder: String,
    pub path: String,
    /// 从文件名得到的报告标题。没有明显的报告时为空。
    pub title: Option<String>,
    pub label: Option<String>,
    pub round: Option<u32>,
    /// 目录名中的原始短号。手工添加的资料为空串。
    pub hint: String,
    pub oid: Option<Oid>,
    pub state: LinkState,
    pub presence: Presence,
    pub files: usize,
    /// 第一层文件中最近的修改时间。
    pub modified_ms: Option<i64>,
    /// 由用户手工添加，或者由用户指定过位置。其余的是扫描给出的建议。
    pub manual: bool,
    /// 目录后来登记成了项目或工作树。关联仍然有效，但需要用户复核。
    pub registered: Option<RegisteredAs>,
}

/// 资料目录现在同时是哪个项目，或者哪个项目的工作树。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RegisteredAs {
    pub project_id: ProjectId,
    pub project: String,
    pub worktree: bool,
}

impl App {
    pub async fn project_view(&self, id: &ProjectId) -> AppResult<ProjectView> {
        let seq = self.updates.seq();
        let catalog = self.store.catalog().await?;
        let project = catalog
            .project(id)
            .ok_or_else(|| AppError::not_found("项目"))?;

        let folders = self
            .read_folders(
                &catalog.roots,
                catalog.links_of(id).map(|link| link.key.clone()).collect(),
            )
            .await?;
        let places = self.places(&catalog, project).await?;
        let (commits, issue) = self.referenced_commits(&catalog, project).await;

        let mut materials: Vec<_> = catalog
            .links_of(id)
            .map(|link| material_view(&catalog, project, link, folders.get(&link.key)))
            .collect();
        sort_materials(&mut materials, &commits);
        let (outside, retained) = self.beyond_roots(&catalog, id);
        // 登记着它的那个项目可能已经随工作区移除。
        let mut held = self.worktrees_held(id);
        held.retain(|item| catalog.project(&item.project_id).is_some());

        Ok(ProjectView {
            seq,
            presence: places.presence[&project.key],
            worktrees: catalog
                .worktrees_of(id)
                .filter(|tree| catalog.covers(&tree.key))
                .map(|tree| WorktreeView {
                    id: tree.id.clone(),
                    name: tree.key.name().to_owned(),
                    path: tree.display_path.clone(),
                    main: tree.key == project.key,
                    branch: tree.branch.clone(),
                    head: tree.head.clone(),
                    checked_ms: tree.checked_ms,
                    presence: places.presence[&tree.key],
                })
                .collect(),
            outside,
            retained,
            held,
            materials,
            commits,
            entries: places.listing.entries,
            entries_truncated: places.listing.truncated,
            issue,
            project: card(
                &catalog,
                project,
                places.presence[&project.key] == Presence::Missing,
            ),
        })
    }

    /// 不在任何工作区里的工作树：Git 登记过的，以及记录还在的。同一处只列一次。
    fn beyond_roots(
        &self,
        catalog: &Catalog,
        id: &ProjectId,
    ) -> (Vec<String>, Vec<RetainedWorktree>) {
        let known: Vec<_> = catalog
            .worktrees_of(id)
            .filter(|tree| !catalog.covers(&tree.key))
            .collect();
        let place = |path: &str| PathKey::from_canonical(Path::new(path));
        // 工作区可能是经由链接选中的，两种写法说的都是同一个目录。
        let is_known = |key: &PathKey| {
            known.iter().any(|tree| {
                let shown = place(&tree.display_path);
                tree.key.same_place(key) || shown.is_some_and(|shown| shown.same_place(key))
            })
        };
        let mut listed = self.worktrees_outside(id);
        // 核实仓库之后才添加了它所在的工作区时，它已经不算在外面。
        listed
            .retain(|path| place(path).is_none_or(|key| !is_known(&key) && !catalog.covers(&key)));
        let paths = known.iter().map(|tree| tree.display_path.clone());
        let retained = known.iter().map(|tree| RetainedWorktree {
            id: tree.id.clone(),
            path: tree.display_path.clone(),
        });
        (paths.chain(listed).collect(), retained.collect())
    }

    /// 用户主动打开项目。只有这个动作会影响列表排序。
    pub async fn open_project(&self, id: &ProjectId) -> AppResult<()> {
        self.store.touch_project(id, self.clock.now_ms()).await?;
        self.updates.publish(Change::Catalog);
        Ok(())
    }

    pub async fn edit_project(&self, id: &ProjectId, mut edit: ProjectEdit) -> AppResult<()> {
        if let Some(name) = &mut edit.name {
            *name = name.trim().to_owned();
            if name.is_empty() || name.chars().count() > 80 {
                return Err(AppError::invalid("显示名需要 1 到 80 个字。"));
            }
        }
        self.store.edit_project(id, edit).await?;
        self.updates.publish(Change::Catalog);
        self.updates.publish(Change::Project {
            project_id: id.clone(),
        });
        Ok(())
    }

    async fn places(&self, catalog: &Catalog, project: &Project) -> AppResult<Places> {
        let mut keys = vec![project.key.clone()];
        keys.extend(
            catalog
                .worktrees_of(&project.id)
                .filter(|tree| catalog.covers(&tree.key))
                .map(|tree| tree.key.clone()),
        );
        let plain = !project
            .markers
            .contains(&crate::domain::marker::Marker::Git);
        let (roots, base) = (catalog.roots.clone(), project.key.clone());
        blocking(move || {
            let presence: HashMap<_, _> = keys
                .into_iter()
                .map(|key| (key.clone(), presence_in(&roots, &key)))
                .collect();
            let listing = containing(&roots, &base)
                .filter(|_| plain)
                .and_then(|root| fs::verify(&root.key, &base).ok())
                .and_then(|dir| first_level(&dir, MAX_ENTRIES).ok())
                .unwrap_or_default();
            Ok::<_, AppError>(Places { presence, listing })
        })
        .await
    }

    /// 查询工作树与资料引用的提交。失败时带回原因，不影响其余内容。
    async fn referenced_commits(
        &self,
        catalog: &Catalog,
        project: &Project,
    ) -> (Vec<CommitInfo>, Option<AppError>) {
        if project.git_access != GitAccess::Allowed {
            return (Vec::new(), None);
        }
        let heads = catalog
            .worktrees_of(&project.id)
            .filter(|tree| catalog.covers(&tree.key))
            .filter_map(|tree| tree.head.clone());
        let linked = catalog
            .links_of(&project.id)
            .filter_map(|link| link.oid.clone());
        let oids: Vec<Oid> = heads
            .chain(linked)
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        let result = async {
            let scope = self.git_scope(&project.id, None).await?;
            Ok::<_, AppError>(self.git().commits(&scope.dir, &oids).await?)
        };
        match result.await {
            Ok(commits) => (commits, None),
            Err(error) => (Vec::new(), Some(error)),
        }
    }
}

struct Places {
    presence: HashMap<PathKey, Presence>,
    listing: Listing,
}

pub(super) fn presence_in(roots: &[Root], key: &PathKey) -> Presence {
    match containing(roots, key) {
        Some(root) => fs::presence(&root.key, key),
        None => Presence::Unknown,
    }
}

pub(super) fn material_view(
    catalog: &Catalog,
    project: &Project,
    link: &MaterialLink,
    folder: Option<&FolderState>,
) -> MaterialView {
    let evidence = parse_folder_name(project.key.name(), link.key.name());
    let listing: Option<&Arc<Listing>> = folder.and_then(|folder| folder.listing.as_ref());
    // 隐藏的项目是用户已经排除的误判，不再提醒。
    let registered = catalog.occupant(&link.key).filter(|item| !item.hidden);
    MaterialView {
        id: link.material_id.clone(),
        folder: link.key.name().to_owned(),
        path: link.display_path.clone(),
        title: listing.and_then(|list| report_title(list.files().map(|file| &file.name[..]))),
        round: evidence.as_ref().and_then(|evidence| evidence.round),
        label: evidence.and_then(|evidence| evidence.label),
        hint: link.hint.clone(),
        oid: link.oid.clone(),
        state: link.state,
        presence: folder.map_or(Presence::Unknown, |folder| folder.presence),
        files: listing.map_or(0, |list| list.files().count()),
        modified_ms: listing
            .and_then(|list| list.files().filter_map(|file| file.modified_ms).max()),
        manual: link.manual,
        registered: registered.map(|item| RegisteredAs {
            project_id: item.id.clone(),
            project: item.name.clone(),
            worktree: item.key != link.key,
        }),
    }
}

/// 提交较新的在前，同一提交内轮次较大的在前，未解析的排在最后。
fn sort_materials(materials: &mut [MaterialView], commits: &[CommitInfo]) {
    let times: HashMap<&Oid, i64> = commits
        .iter()
        .map(|commit| (&commit.oid, commit.committed_ms))
        .collect();
    materials.sort_by_cached_key(|item| {
        let committed = item.oid.as_ref().and_then(|oid| times.get(oid)).copied();
        (
            std::cmp::Reverse(committed),
            item.oid.clone(),
            std::cmp::Reverse(item.round),
            std::cmp::Reverse(item.modified_ms),
            item.folder.clone(),
        )
    });
}
