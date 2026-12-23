//! 目录移动后重新定位。
//!
//! 先给出核对依据，用户确认后才改绑。项目编号不变，因此书签、确认过的资料和历史都保留。

use serde::Serialize;
use ts_rs::TS;

use super::project::presence_in;
use super::repository::display_under;
use super::roots::Place;
use super::updates::Change;
use super::{App, blocking};
use crate::adapters::fs::{self, Presence};
use crate::adapters::sqlite::{MovedMaterial, Relocation, StoreError};
use crate::domain::catalog::{Catalog, GitAccess, Project, Root, containing};
use crate::domain::fingerprint::Fingerprint;
use crate::domain::ids::{ProjectId, RootId};
use crate::domain::location::PathKey;
use crate::domain::marker::Marker;
use crate::error::{AppError, AppResult, ErrorCode};

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RelocationPreview {
    pub project_id: ProjectId,
    pub old_path: String,
    pub place: Place,
    pub same_name: bool,
    /// 之前记录过的提交有多少能在新位置找到。没有可核对的记录时为空。
    pub commits: Option<KnownCommits>,
    /// 会随项目一起改绑的同名资料目录数量。
    pub materials: usize,
    /// 新位置已经登记成另一个项目时，它的名称。确认后两者合并。
    pub merges: Option<String>,
    /// 以上内容的指纹，确认时原样传回。
    pub seen: Fingerprint,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct KnownCommits {
    pub known: usize,
    pub total: usize,
}

struct Checked {
    preview: RelocationPreview,
    relocation: Relocation,
}

impl App {
    /// 核对新位置。用户指定了具体目录，因此可以在那里运行只读查询。
    pub async fn preview_relocation(
        &self,
        project: &ProjectId,
        root: &RootId,
        rel: &str,
    ) -> AppResult<RelocationPreview> {
        Ok(self.check_relocation(project, root, rel).await?.preview)
    }

    /// 用户确认了 `seen` 这份预览。重新核对一遍，结果和它不同时不改绑，要求再看一次。
    pub async fn confirm_relocation(
        &self,
        project: &ProjectId,
        root: &RootId,
        rel: &str,
        seen: Fingerprint,
    ) -> AppResult<()> {
        let checked = self.check_relocation(project, root, rel).await?;
        if checked.preview.seen != seen {
            return Err(StoreError::Stale.into());
        }
        self.apply_relocation(project, checked.relocation).await
    }

    /// 不经过界面确认，按此刻核对的结果改绑。
    pub async fn relocate_project(
        &self,
        project: &ProjectId,
        root: &RootId,
        rel: &str,
    ) -> AppResult<()> {
        let checked = self.check_relocation(project, root, rel).await?;
        self.apply_relocation(project, checked.relocation).await
    }

    /// 写入核对过的结果，然后刷新仓库和资料。
    async fn apply_relocation(&self, project: &ProjectId, to: Relocation) -> AppResult<()> {
        let merged = to.merges.clone();
        self.store.relocate_project(project, to).await?;
        if let Some(merged) = merged {
            self.merge_in_reports(&merged, project);
        }
        // 改绑已经完成。刷新失败时由项目页说明原因。
        let _ = self.refresh_project(project).await;
        self.updates.publish(Change::Catalog);
        self.updates.publish(Change::Project {
            project_id: project.clone(),
        });
        Ok(())
    }

    async fn check_relocation(
        &self,
        id: &ProjectId,
        root: &RootId,
        rel: &str,
    ) -> AppResult<Checked> {
        let catalog = self.store.catalog().await?;
        let project = catalog
            .project(id)
            .ok_or_else(|| AppError::not_found("项目"))?;
        let (root, key) = self.locate_place(root, rel).await?;
        let (roots, old) = (catalog.roots.clone(), project.key.clone());
        let presence = blocking(move || Ok::<_, AppError>(presence_in(&roots, &old))).await?;
        if presence == Presence::Present {
            return Err(AppError::invalid("原来的目录还在，不需要重新定位。"));
        }
        let (commits, common_dir) = self.check_repository(&catalog, project, &key).await?;
        let materials = moved_materials(&catalog, project, &key).await?;
        let merges = catalog.projects.iter().find(|other| other.key == key);
        let relocation = Relocation {
            from: project.key.clone(),
            display_path: display_under(&root, &key),
            root_id: root.id.clone(),
            common_dir,
            materials,
            merges: merges.map(|other| other.id.clone()),
            key,
        };
        if let Some(materials) = relocation.contradictions(id, &catalog) {
            return Err(AppError::invalid(format!(
                "改到这里要合并两边的记录，但是{materials}在两边的决定不同，只能留下一个。\
                 请先对其中一边撤销确认或恢复建议，再重新选择位置。",
            )));
        }
        let merges = merges.map(|other| other.name.clone());
        Ok(Checked {
            preview: RelocationPreview {
                project_id: id.clone(),
                old_path: project.display_path.clone(),
                same_name: project.key.name() == relocation.key.name(),
                commits,
                materials: relocation.materials.len(),
                seen: Fingerprint::of(&(&relocation, commits, &merges)),
                merges,
                place: Place {
                    root_id: root.id,
                    rel: rel.to_owned(),
                    path: relocation.display_path.clone(),
                },
            },
            relocation,
        })
    }

    /// 仓库项目要求新位置也是仓库，并且至少认得一个记录过的提交。
    async fn check_repository(
        &self,
        catalog: &Catalog,
        project: &Project,
        key: &PathKey,
    ) -> AppResult<(Option<KnownCommits>, Option<PathKey>)> {
        let recorded: Vec<_> = catalog
            .worktrees_of(&project.id)
            .filter_map(|tree| tree.head.clone())
            .chain(
                catalog
                    .links_of(&project.id)
                    .filter_map(|link| link.oid.clone()),
            )
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        let registered = catalog.worktrees_of(&project.id).next().is_some();
        if !registered
            || project.git_access != GitAccess::Allowed
            || !project.markers.contains(&Marker::Git)
        {
            return Ok((None, None));
        }
        let (dir, git) = (key.as_path().to_path_buf(), self.git());
        let identity = git.identify(&dir).await?;
        let (top, common) = (identity.top_level, identity.common_dir);
        let expected = key.clone();
        let common = blocking(move || {
            if let Some(top) = top
                && !expected.same_place(&fs::locate(&top)?)
            {
                return Err(AppError::new(
                    ErrorCode::NotARepository,
                    "这个目录位于另一个仓库内部，请选择仓库的顶层目录。",
                ));
            }
            PathKey::from_canonical(&std::fs::canonicalize(&common)?)
                .ok_or_else(|| AppError::new(ErrorCode::NotARepository, "找不到公共 Git 目录。"))
        })
        .await?;
        if recorded.is_empty() {
            return Ok((None, Some(common)));
        }
        let known = git.commits(&dir, &recorded).await?.len();
        if known == 0 {
            return Err(AppError::new(
                ErrorCode::RepoChanged,
                "这个仓库里没有之前记录过的任何提交，应当不是同一个项目。请把它作为新项目登记。",
            ));
        }
        let total = recorded.len();
        Ok((Some(KnownCommits { known, total }), Some(common)))
    }

    /// 新位置在扫描结果里写的还是并进来的那个项目，改成它现在归属的。
    fn merge_in_reports(&self, from: &ProjectId, into: &ProjectId) {
        let mut session = self.session.lock().unwrap();
        for report in session.reports.values_mut() {
            let projects = report.projects.iter_mut().map(|item| &mut item.project_id);
            let linked = report.linked.iter_mut().map(|item| &mut item.project_id);
            let folders = report.folders.iter_mut();
            let materials = folders.flat_map(|item| &mut item.material_of);
            for id in projects.chain(linked).chain(materials) {
                if id == from {
                    *id = into.clone();
                }
            }
        }
    }
}

/// 整个上级目录一起移动时，项目旁边的资料也跟着走了。原处已经没有、新位置旁边又有同名目录的，
/// 随项目一起改绑。
async fn moved_materials(
    catalog: &Catalog,
    project: &Project,
    key: &PathKey,
) -> AppResult<Vec<MovedMaterial>> {
    let (Some(old_parent), Some(new_parent)) = (project.key.parent(), key.parent()) else {
        return Ok(Vec::new());
    };
    if old_parent == new_parent {
        return Ok(Vec::new());
    }
    let links: Vec<_> = catalog
        .links_of(&project.id)
        .filter(|link| link.key.parent().as_ref() == Some(&old_parent))
        .map(|link| (link.material_id.clone(), link.key.clone()))
        .collect();
    let roots: Vec<Root> = catalog.roots.clone();
    blocking(move || {
        Ok::<_, AppError>(
            links
                .into_iter()
                .filter_map(|(id, old)| {
                    let moved = new_parent.child(old.name());
                    let root = containing(&roots, &moved)?;
                    let gone = presence_in(&roots, &old) != Presence::Present;
                    (gone && fs::verify(&root.key, &moved).is_ok()).then(|| MovedMaterial {
                        id,
                        root_id: root.id.clone(),
                        display_path: display_under(root, &moved),
                        key: moved,
                    })
                })
                .collect(),
        )
    })
    .await
}
