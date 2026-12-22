//! 资料候选的匹配、依据展示与人工确认。

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde::Serialize;
use tokio_util::sync::CancellationToken;
use ts_rs::TS;

use super::access::verify_in_roots;
use super::project::{MaterialView, material_view};
use super::repository::display_under;
use super::updates::Change;
use super::{App, blocking};
use crate::adapters::fs::discover::{FoundFolder, sibling_folders};
use crate::adapters::fs::listing::FolderEntry;
use crate::adapters::git::{CommitInfo, GitResult};
use crate::adapters::sqlite::{FoundMaterial, LinkSeen, ReviewDecision};
use crate::domain::catalog::{GitAccess, MaterialLink, Project, containing};
use crate::domain::ids::{MaterialId, ProjectId, RootId};
use crate::domain::location::PathKey;
use crate::domain::material::{
    Evidence, NameEvidence, Resolution, RevHint, as_candidate, parse_folder_name,
};
use crate::domain::oid::{HexPrefix, Oid};
use crate::domain::scan::{Generation, Reading};
use crate::error::{AppError, AppResult, ErrorCode};

/// 一份资料的匹配依据和文件清单。
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MaterialDetail {
    pub material: MaterialView,
    /// 目录名里的短号，可能不止一个。手工添加且名称不含短号时为空。
    pub hints: Vec<String>,
    /// 用目录名里的短号重新解析的结果。
    pub resolution: Option<Resolution>,
    /// 短号可能对应的提交，以及资料当前关联的提交。
    pub commits: Vec<CommitInfo>,
    pub entries: Vec<FolderEntry>,
    pub entries_truncated: bool,
    /// 暂时读不到仓库的原因。
    pub issue: Option<AppError>,
}

/// 一次匹配以什么为准，以及什么时候该停下。
pub(super) struct Matching<'a> {
    pub generation: &'a Generation,
    /// 列出目录之前领取的序号。
    pub reading: &'a Reading,
    /// 停止之后不再查询，已经查完的目录照常写入。
    pub cancel: &'a CancellationToken,
    /// 刚刚核实过、确定读不到仓库的项目。
    pub unreadable: &'a HashSet<ProjectId>,
}

impl App {
    pub async fn material_detail(
        &self,
        project: &ProjectId,
        material: &MaterialId,
    ) -> AppResult<MaterialDetail> {
        let catalog = self.store.catalog().await?;
        let link = catalog
            .links_of(project)
            .find(|link| &link.material_id == material)
            .ok_or_else(|| AppError::not_found("资料"))?;
        let project = catalog
            .project(project)
            .ok_or_else(|| AppError::not_found("项目"))?;
        let folders = self
            .read_folders(&catalog.roots, vec![link.key.clone()])
            .await?;
        let folder = folders.get(&link.key);
        let listing = folder.and_then(|folder| folder.listing.as_deref());

        let evidence = parse_folder_name(project.key.name(), link.key.name());
        let hints = match evidence.as_ref().map(|evidence| &evidence.hint) {
            Some(RevHint::One { text, .. }) => vec![text.clone()],
            Some(RevHint::Many(texts)) => texts.clone(),
            None => Vec::new(),
        };
        let explained = self.explain(project, link, &hints).await;
        let (resolution, commits, issue) = match explained {
            Ok((resolution, commits)) => (resolution, commits, None),
            Err(error) => (None, Vec::new(), Some(error)),
        };
        Ok(MaterialDetail {
            material: material_view(&catalog, project, link, folder),
            hints,
            resolution,
            commits,
            entries: listing.map(|list| list.entries.clone()).unwrap_or_default(),
            entries_truncated: listing.is_some_and(|list| list.truncated),
            issue,
        })
    }

    async fn explain(
        &self,
        project: &Project,
        link: &MaterialLink,
        hints: &[String],
    ) -> AppResult<(Option<Resolution>, Vec<CommitInfo>)> {
        let scope = self.git_scope(&project.id, None).await?;
        let mut oids: Vec<Oid> = link.oid.iter().cloned().collect();
        let mut resolution = (hints.len() > 1).then_some(Resolution::SeveralHints);
        for hint in hints {
            let Some(prefix) = HexPrefix::parse(hint) else {
                continue;
            };
            let found = self.resolve_prefix(&scope.dir, &prefix).await?;
            oids.extend(found.candidates());
            resolution.get_or_insert(found);
        }
        oids.sort_unstable();
        oids.dedup();
        let commits = self.git().commits(&scope.dir, &oids).await?;
        Ok((resolution, commits))
    }

    /// 手工把一个目录加为资料。选定版本时直接确认，否则留作待确认。
    pub async fn attach_material(
        &self,
        project: &ProjectId,
        root: &RootId,
        rel: &str,
        oid: Option<Oid>,
    ) -> AppResult<MaterialId> {
        let scope = self.git_scope(project, None).await?;
        if let Some(oid) = &oid {
            self.require_commit(&scope.dir, oid).await?;
        }
        let (root, key) = self.locate_place(root, rel).await?;
        let catalog = self.store.catalog().await?;
        let is_root = catalog.roots.iter().any(|root| root.key == key);
        if is_root || catalog.occupant(&key).is_some() {
            return Err(AppError::invalid(
                "这个目录已经是工作区、项目或工作树，不能再作为资料。",
            ));
        }
        let name = self.store.project(project).await?.key.name().to_owned();
        let hint = parse_folder_name(&name, key.name()).map(|evidence| evidence.hint.text());
        let item = FoundMaterial {
            root_id: root.id.clone(),
            display_path: display_under(&root, &key),
            key,
            hint: hint.unwrap_or_default(),
            oid,
        };
        let link = self.store.attach_material(project, item).await?;
        let _ = self.index_project(project).await;
        self.updates.publish(Change::Project {
            project_id: project.clone(),
        });
        Ok(link.material_id)
    }

    /// 资料目录移动后，由用户指定新位置。关联与书签保持不变。
    pub async fn relocate_material(
        &self,
        project: &ProjectId,
        material: &MaterialId,
        root: &RootId,
        rel: &str,
    ) -> AppResult<()> {
        let link = self.store.link(project, material).await?;
        let (root, key) = self.locate_place(root, rel).await?;
        let roots = self.store.roots().await?;
        if verify_in_roots(&roots, &link.key).await.is_ok() {
            return Err(AppError::invalid("原来的目录还在，不需要重新定位。"));
        }
        let display_path = display_under(&root, &key);
        self.store
            .relocate_material(material, &root.id, &key, &display_path)
            .await?;
        let _ = self.index_project(project).await;
        self.updates.publish(Change::Catalog);
        self.updates.publish(Change::Project {
            project_id: project.clone(),
        });
        Ok(())
    }

    async fn require_commit(&self, dir: &Path, oid: &Oid) -> AppResult<()> {
        let known = self.git().commits(dir, std::slice::from_ref(oid)).await?;
        if known.is_empty() {
            return Err(AppError::new(
                ErrorCode::UnknownRev,
                "本地仓库里没有这个提交，请先选择另一个版本。",
            )
            .with("oid", oid.as_str()));
        }
        Ok(())
    }

    /// 列出项目旁边的普通目录并重新匹配。项目就是工作区根时，旁边的目录不在授权范围内。
    pub(super) async fn match_siblings_of(
        &self,
        project: &ProjectId,
        generation: &Generation,
    ) -> AppResult<()> {
        let reading = self.readings.begin();
        let project = self.store.project(project).await?;
        let roots = self.store.roots().await?;
        let Some(parent) = project
            .key
            .parent()
            .filter(|parent| containing(&roots, parent).is_some())
        else {
            return Ok(());
        };
        let (dir, limits) = (parent.clone(), self.limits.clone());
        let folders = blocking(move || {
            sibling_folders(&dir, &limits)
                .map_err(|error| AppError::new(ErrorCode::AccessDenied, error.to_string()))
        })
        .await?;
        let matching = Matching {
            generation,
            reading: &reading,
            cancel: &CancellationToken::new(),
            unreadable: &HashSet::new(),
        };
        let failed = self.match_folders(&parent, &folders, matching).await?;
        // 旁边的项目读不到时，由它自己的页面说明。
        match failed.into_iter().find(|(key, _)| key == &project.key) {
            Some((_, error)) => Err(error),
            None => Ok(()),
        }
    }

    /// 匹配同一个上级目录下的项目与普通目录。返回这一轮解析出错的项目的位置和原因。
    ///
    /// 先按项目名边界精确匹配，再到各候选仓库里解析。多个仓库都能解析时各记一条候选，
    /// 不按名字长短或相似度替用户选择。一个仓库出错只影响它自己：它已有的候选保持不变，其余
    /// 项目照常更新。
    pub(super) async fn match_folders(
        &self,
        parent: &PathKey,
        folders: &[FoundFolder],
        matching: Matching<'_>,
    ) -> AppResult<Vec<(PathKey, AppError)>> {
        let catalog = self.store.catalog().await?;
        let projects = catalog.projects.iter().map(|item| &item.key);
        let worktrees = catalog.worktrees.iter().map(|item| &item.key);
        let occupied: HashSet<&PathKey> = projects.chain(worktrees).collect();
        let mut neighbours = Vec::new();
        for project in &catalog.projects {
            let adjacent = project.key.parent().as_ref() == Some(parent);
            if adjacent && project.git_access == GitAccess::Allowed {
                let dir = match matching.unreadable.contains(&project.id) {
                    true => None,
                    false => self.git_scope(&project.id, None).await.ok(),
                };
                neighbours.push(Neighbour {
                    project,
                    dir: dir.map(|scope| scope.dir),
                });
            }
        }

        let mut checked = Vec::new();
        let mut found: HashMap<ProjectId, Vec<FoundMaterial>> = HashMap::new();
        let mut resolver = Resolver {
            app: self,
            cancel: matching.cancel,
            neighbours,
            failed: Vec::new(),
            cache: HashMap::new(),
        };
        for folder in folders {
            if matching.cancel.is_cancelled() {
                break;
            }
            if occupied.contains(&folder.key) {
                // 登记成项目或工作树之后不再是资料，留下的旧建议一并收回。
                checked.push(folder.key.clone());
                continue;
            }
            let Some(root) = containing(&catalog.roots, &folder.key) else {
                continue;
            };
            let Some(evidence) = resolver.evidence_for(folder.key.name()).await else {
                continue;
            };
            checked.push(folder.key.clone());
            for (project, item) in evidence {
                found.entry(project).or_default().push(FoundMaterial {
                    root_id: root.id.clone(),
                    key: folder.key.clone(),
                    display_path: display_under(root, &folder.key),
                    oid: item.resolution.commit().cloned(),
                    hint: item.hint,
                });
            }
        }
        let writer = self
            .store
            .scan_writer(matching.generation, matching.reading);
        let readable = resolver.neighbours.iter().filter(|it| it.dir.is_some());
        for Neighbour { project, .. } in readable {
            let items = found.remove(&project.id).unwrap_or_default();
            writer
                .apply_materials(&project.id, checked.clone(), items)
                .await?;
        }
        Ok(resolver.failed)
    }

    /// 确认、忽略或恢复一条关联。确认前重新核实提交与目录都还在。
    pub async fn review_material(
        &self,
        project: &ProjectId,
        material: &MaterialId,
        seen: LinkSeen,
        decision: ReviewDecision,
    ) -> AppResult<MaterialLink> {
        if let ReviewDecision::Confirm { oid } = &decision {
            let scope = self.git_scope(project, None).await?;
            self.require_commit(&scope.dir, oid).await?;
            let link = self.store.link(project, material).await?;
            let roots = self.store.roots().await?;
            verify_in_roots(&roots, &link.key).await?;
        }
        let link = self.store.review(project, material, seen, decision).await?;
        self.updates.publish(Change::Project {
            project_id: project.clone(),
        });
        Ok(link)
    }

    pub(super) async fn resolve_prefix(
        &self,
        dir: &Path,
        prefix: &HexPrefix,
    ) -> GitResult<Resolution> {
        let objects = self.git().objects_with_prefix(dir, prefix).await?;
        Ok(Resolution::from_objects(&objects))
    }
}

/// 同一个上级目录下、已经许可的一个项目。
struct Neighbour<'a> {
    project: &'a Project,
    /// 可以查询的目录。读不到仓库时为空，这一轮不改动它的候选。
    dir: Option<PathBuf>,
}

/// 一轮匹配中重复出现的短号只查询一次。
struct Resolver<'a> {
    app: &'a App,
    cancel: &'a CancellationToken,
    neighbours: Vec<Neighbour<'a>>,
    failed: Vec<(PathKey, AppError)>,
    cache: HashMap<(ProjectId, HexPrefix), Resolution>,
}

impl Resolver<'_> {
    /// 目录名符合哪些项目。中途停止，或者说不清属于谁时返回空，已有的记录保持不变。
    async fn evidence_for(&mut self, folder: &str) -> Option<Vec<(ProjectId, Evidence)>> {
        let mut evidence = Vec::new();
        let mut unclear = false;
        for index in 0..self.neighbours.len() {
            let Neighbour { project, dir } = &self.neighbours[index];
            let Some(NameEvidence { hint, .. }) = parse_folder_name(project.key.name(), folder)
            else {
                continue;
            };
            let Some(dir) = dir.clone() else {
                unclear = true;
                continue;
            };
            let project = *project;
            let resolution = match &hint {
                RevHint::Many(_) => Resolution::SeveralHints,
                RevHint::One { prefix, .. } => match self.resolve(project, &dir, prefix).await? {
                    Ok(resolution) => resolution,
                    Err(error) => {
                        self.failed.push((project.key.clone(), error));
                        self.neighbours[index].dir = None;
                        unclear = true;
                        continue;
                    }
                },
            };
            if let Some(item) = as_candidate(&hint, resolution) {
                evidence.push((project.id.clone(), item));
            }
        }
        // 名称同时符合几个项目时，只保留确实能解析的仓库。都解析不了就全部留给用户判断。
        if evidence
            .iter()
            .any(|(_, item)| item.resolution.commit().is_some())
        {
            evidence.retain(|(_, item)| item.resolution.commit().is_some());
        } else if unclear {
            // 也许正好属于那个读不到的仓库。
            return None;
        }
        Some(evidence)
    }

    /// 停止时返回空，并放弃正在进行的查询。
    async fn resolve(
        &mut self,
        project: &Project,
        dir: &Path,
        prefix: &HexPrefix,
    ) -> Option<AppResult<Resolution>> {
        let key = (project.id.clone(), prefix.clone());
        if let Some(known) = self.cache.get(&key) {
            return Some(Ok(known.clone()));
        }
        let resolved = tokio::select! {
            biased;
            () = self.cancel.cancelled() => return None,
            resolved = self.app.resolve_prefix(dir, prefix) => resolved,
        };
        Some(match resolved {
            Ok(resolution) => {
                self.cache.insert(key, resolution.clone());
                Ok(resolution)
            }
            Err(error) => Err(error.into()),
        })
    }
}
