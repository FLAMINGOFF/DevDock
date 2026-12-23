//! 续做书签：保存当时的位置与版本，恢复前逐项核对。
//!
//! 恢复只产生一份核对结果。这里不切分支、不改文件，也不启动任何任务。

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::open::file_in;
use super::overview::{BookmarkView, bookmark_view};
use super::updates::Change;
use super::{App, access::verify_in_roots, project::presence_in};
use crate::adapters::fs::Presence;
use crate::adapters::git::CommitInfo;
use crate::adapters::sqlite::StoreError;
use crate::domain::catalog::{
    Bookmark, BookmarkedMaterial, BookmarkedTask, Catalog, GitAccess, Project,
};
use crate::domain::fingerprint::Fingerprint;
use crate::domain::ids::{BookmarkId, MaterialId, ProjectId, TaskId, WorktreeId};
use crate::domain::marker::Marker;
use crate::domain::material::LinkState;
use crate::domain::oid::Oid;
use crate::error::{AppError, AppResult};

const MAX_NOTE: usize = 500;

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct BookmarkDraft {
    /// 更新已有书签时传入它的编号。
    pub id: Option<BookmarkId>,
    pub project_id: ProjectId,
    pub worktree_id: Option<WorktreeId>,
    pub material_id: Option<MaterialId>,
    /// 资料目录内的文件，`/` 分隔。
    pub file: Option<String>,
    /// 与书签绑定同一个目录的任务。
    pub task_id: Option<TaskId>,
    pub note: String,
}

/// 恢复前的核对结果。每一项都同时给出保存值和现值，由用户决定怎么继续。
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ResumePlan {
    pub bookmark: BookmarkView,
    pub project: String,
    pub directory: DirectoryCheck,
    pub version: VersionCheck,
    pub material: Option<MaterialCheck>,
    pub task: Option<TaskCheck>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DirectoryCheck {
    pub saved: String,
    pub current: String,
    pub presence: Presence,
    /// 不在任何工作区里，例如所在的工作区已经移除。重新添加之后才能读取。
    pub outside: bool,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum VersionCheck {
    /// 普通目录或空仓库，保存时没有版本。
    NotRecorded,
    Same {
        commit: CommitInfo,
    },
    Changed {
        from: CommitInfo,
        to: CommitInfo,
        /// 当前版本独有的提交数。
        ahead: u64,
        /// 保存时的版本独有的提交数。大于零说明历史被改写或换过分支。
        behind: u64,
        files: usize,
    },
    /// 保存时的提交已不在本地仓库。
    Lost {
        oid: Oid,
        current: Option<CommitInfo>,
    },
    /// 现在读不到仓库，无法核对。
    Unknown {
        oid: Oid,
        reason: AppError,
    },
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MaterialCheck {
    pub saved_path: String,
    pub current_path: String,
    pub presence: Presence,
    pub state: LinkState,
    pub saved_oid: Option<Oid>,
    pub current_oid: Option<Oid>,
    /// 书签指定的文件是否还在。没有指定文件时为空。
    pub file_present: Option<bool>,
}

/// 恢复不会启动任务，这里只说明它和保存时是否相同。
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TaskCheck {
    pub id: TaskId,
    pub name: String,
    pub saved_revision: u32,
    pub current_revision: u32,
    /// 任务现在绑定到别的目录。
    pub moved: bool,
}

impl App {
    pub async fn save_bookmark(&self, draft: BookmarkDraft) -> AppResult<BookmarkView> {
        self.write_bookmark(draft, None).await
    }

    /// 更新界面上显示的那一版书签。它在那之后变过时拒绝，用户先看到现在的内容再决定。
    pub async fn update_bookmark(
        &self,
        draft: BookmarkDraft,
        seen: Fingerprint,
    ) -> AppResult<BookmarkView> {
        self.write_bookmark(draft, Some(seen)).await
    }

    /// 更新会整条换掉原来的书签。和原来相同的部分现在读不到时，沿用它记下的内容，不因此丢掉，
    /// 也不因此拒绝。
    async fn write_bookmark(
        &self,
        draft: BookmarkDraft,
        seen: Option<Fingerprint>,
    ) -> AppResult<BookmarkView> {
        let catalog = self.store.catalog().await?;
        let project = catalog
            .project(&draft.project_id)
            .ok_or_else(|| AppError::not_found("项目"))?;
        let note = draft.note.trim();
        if note.chars().count() > MAX_NOTE {
            return Err(AppError::invalid(format!("备注最多 {MAX_NOTE} 个字。")));
        }
        let before = match &draft.id {
            None => None,
            Some(id) => {
                let known = catalog.bookmark(id);
                let own = known.filter(|item| item.project_id == project.id);
                Some(own.ok_or_else(|| AppError::not_found("书签"))?)
            }
        };
        if let (Some(before), Some(seen)) = (before, &seen)
            && Fingerprint::of(before) != *seen
        {
            return Err(StoreError::Stale.into());
        }
        let (key, display_path) = catalog
            .directory(&project.id, draft.worktree_id.as_ref())
            .ok_or_else(|| AppError::not_found("工作树"))?;
        // 版本和任务都属于工作目录，换了目录就不能沿用。
        let stayed = before.filter(|item| {
            let worktrees = [&item.worktree_id, &draft.worktree_id];
            same_directory(&catalog, &project.id, worktrees)
        });
        if stayed.is_none() {
            verify_in_roots(&catalog.roots, key).await?;
        }
        let head = self.current_head(project, draft.worktree_id.as_ref());
        let item = Bookmark {
            head: match head.await {
                Some(head) => head,
                None => stayed.and_then(|item| item.head.clone()),
            },
            material: material_to_save(&catalog, &draft, before).await?,
            task: task_to_save(&catalog, &draft, stayed)?,
            project_id: project.id.clone(),
            cwd_display_path: display_path.to_owned(),
            note: note.to_owned(),
            saved_ms: self.clock.now_ms(),
            id: draft.id.unwrap_or_else(BookmarkId::new),
            worktree_id: draft.worktree_id,
        };
        let view = bookmark_view(&catalog, &item);
        self.store.save_bookmark(item, before.cloned()).await?;
        self.updates.publish(Change::Catalog);
        Ok(view)
    }

    /// 读不到仓库时为空，不拿缓存冒充。读到了但还没有提交时，里面的值为空。
    async fn current_head(
        &self,
        project: &Project,
        worktree: Option<&WorktreeId>,
    ) -> Option<Option<Oid>> {
        if project.git_access != GitAccess::Allowed || !project.markers.contains(&Marker::Git) {
            return None;
        }
        let scope = self.git_scope(&project.id, worktree).await.ok()?;
        self.git().head(&scope.dir).await.ok()
    }

    pub async fn delete_bookmark(&self, id: &BookmarkId) -> AppResult<()> {
        self.store.delete_bookmark(id).await?;
        self.updates.publish(Change::Catalog);
        Ok(())
    }

    /// 核对书签里的每一项。只读取，不改变任何东西。
    pub async fn preview_resume(&self, id: &BookmarkId) -> AppResult<ResumePlan> {
        let item = self.store.bookmark(id).await?;
        let catalog = self.store.catalog().await?;
        let project = catalog
            .project(&item.project_id)
            .ok_or_else(|| AppError::not_found("项目"))?;
        let (key, current) = catalog
            .directory(&project.id, item.worktree_id.as_ref())
            .ok_or_else(|| AppError::not_found("工作树"))?;
        let (roots, place) = (catalog.roots.clone(), key.clone());
        let presence =
            super::blocking(move || Ok::<_, AppError>(presence_in(&roots, &place))).await?;
        Ok(ResumePlan {
            bookmark: bookmark_view(&catalog, &item),
            project: project.name.clone(),
            directory: DirectoryCheck {
                saved: item.cwd_display_path.clone(),
                current: current.to_owned(),
                presence,
                outside: !catalog.covers(key),
            },
            version: self.check_version(&item).await?,
            material: self.check_material(&catalog, &item).await?,
            task: check_task(&catalog, &item),
        })
    }

    async fn check_version(&self, item: &Bookmark) -> AppResult<VersionCheck> {
        let Some(saved) = item.head.clone() else {
            return Ok(VersionCheck::NotRecorded);
        };
        let result = async {
            let scope = self
                .git_scope(&item.project_id, item.worktree_id.as_ref())
                .await?;
            let git = self.git();
            let current = git.head(&scope.dir).await?;
            let mut oids = vec![saved.clone()];
            oids.extend(current.clone());
            let known = git.commits(&scope.dir, &oids).await?;
            let find = |oid: &Oid| known.iter().find(|commit| &commit.oid == oid).cloned();
            let current = current.as_ref().and_then(find);
            Ok::<_, AppError>(match (find(&saved), current) {
                (Some(from), Some(to)) if from.oid == to.oid => VersionCheck::Same { commit: to },
                (Some(from), Some(to)) => {
                    let diff = self
                        .diff(&item.project_id, &scope, &from.oid, &to.oid)
                        .await?;
                    VersionCheck::Changed {
                        ahead: diff.ahead,
                        behind: diff.behind,
                        files: diff.totals.files,
                        from,
                        to,
                    }
                }
                (_, current) => VersionCheck::Lost {
                    oid: saved.clone(),
                    current,
                },
            })
        };
        Ok(result
            .await
            .unwrap_or_else(|reason| VersionCheck::Unknown { oid: saved, reason }))
    }

    async fn check_material(
        &self,
        catalog: &Catalog,
        item: &Bookmark,
    ) -> AppResult<Option<MaterialCheck>> {
        let Some(saved) = &item.material else {
            return Ok(None);
        };
        // 外键保证书签引用的关联还在，即使它已被忽略。
        let link = catalog
            .links_of(&item.project_id)
            .find(|link| link.material_id == saved.id)
            .ok_or_else(|| AppError::not_found("资料"))?;
        let dir = verify_in_roots(&catalog.roots, &link.key).await;
        let (roots, key) = (catalog.roots.clone(), link.key.clone());
        let presence =
            super::blocking(move || Ok::<_, AppError>(presence_in(&roots, &key))).await?;
        let file_present = match (&saved.relpath, dir) {
            (None, _) => None,
            (Some(file), Ok(dir)) => Some(file_in(dir, file).await.is_ok()),
            (Some(_), Err(_)) => Some(false),
        };
        Ok(Some(MaterialCheck {
            saved_path: saved.display_path.clone(),
            current_path: link.display_path.clone(),
            presence,
            state: link.state,
            saved_oid: saved.oid.clone(),
            current_oid: link.oid.clone(),
            file_present,
        }))
    }
}

/// 要记下的资料。现在打不开时，只有 `before` 本来就记着同一处才保留它原来的内容。
async fn material_to_save(
    catalog: &Catalog,
    draft: &BookmarkDraft,
    before: Option<&Bookmark>,
) -> AppResult<Option<BookmarkedMaterial>> {
    let Some(id) = &draft.material_id else {
        return Ok(None);
    };
    let link = catalog
        .links_of(&draft.project_id)
        .find(|link| &link.material_id == id)
        .ok_or_else(|| AppError::not_found("资料"))?;
    let opened = async {
        let dir = verify_in_roots(&catalog.roots, &link.key).await?;
        match &draft.file {
            Some(file) => file_in(dir, file).await.map(drop),
            None => Ok(()),
        }
    };
    let Err(error) = opened.await else {
        return Ok(Some(BookmarkedMaterial {
            id: id.clone(),
            display_path: link.display_path.clone(),
            oid: link.oid.clone(),
            relpath: draft.file.clone(),
        }));
    };
    let saved = before.and_then(|item| item.material.clone());
    let saved = saved.filter(|saved| &saved.id == id && saved.relpath == draft.file);
    saved.map(Some).ok_or(error)
}

/// 要记下的任务。它绑定在别处时，只有 `stayed` 本来就记着它才保留，恢复时会说明目录已改。
fn task_to_save(
    catalog: &Catalog,
    draft: &BookmarkDraft,
    stayed: Option<&Bookmark>,
) -> AppResult<Option<BookmarkedTask>> {
    let Some(id) = &draft.task_id else {
        return Ok(None);
    };
    let task = catalog
        .task(id)
        .filter(|task| task.project_id == draft.project_id)
        .ok_or_else(|| AppError::not_found("任务"))?;
    let worktrees = [&task.worktree_id, &draft.worktree_id];
    if same_directory(catalog, &draft.project_id, worktrees) {
        return Ok(Some(BookmarkedTask {
            id: id.clone(),
            revision: task.revision,
        }));
    }
    let saved = stayed.and_then(|item| item.task.clone());
    let saved = saved.filter(|saved| &saved.id == id);
    saved
        .map(Some)
        .ok_or_else(|| AppError::invalid("任务绑定的目录和要保存的目录不同。"))
}

/// 主工作树和项目根是同一个目录，只是登记的方式不同：许可 Git 查询之前绑定的记录没有工作树编号。
/// 所以按目录的位置判断，不比较编号。
fn same_directory(
    catalog: &Catalog,
    project: &ProjectId,
    worktrees: [&Option<WorktreeId>; 2],
) -> bool {
    let [one, other] = worktrees.map(|worktree| {
        let directory = catalog.directory(project, worktree.as_ref());
        directory.map(|(key, _)| key)
    });
    one.is_some() && one == other
}

/// 任务删除时书签里的引用已经一并清空，所以这里总能找到。
fn check_task(catalog: &Catalog, item: &Bookmark) -> Option<TaskCheck> {
    let saved = item.task.as_ref()?;
    let task = catalog.task(&saved.id)?;
    Some(TaskCheck {
        id: saved.id.clone(),
        name: task.name.clone(),
        saved_revision: saved.revision,
        current_revision: task.revision,
        moved: !same_directory(
            catalog,
            &item.project_id,
            [&task.worktree_id, &item.worktree_id],
        ),
    })
}
