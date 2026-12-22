//! 资料候选的匹配与人工确认。

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use super::access::{containing, verify_in_roots};
use super::repository::display_under;
use super::{App, blocking};
use crate::adapters::fs::discover::{FoundFolder, sibling_folders};
use crate::adapters::git::GitResult;
use crate::adapters::sqlite::{FoundMaterial, LinkSeen, ReviewDecision};
use crate::domain::catalog::{GitAccess, MaterialLink, Project};
use crate::domain::ids::{MaterialId, ProjectId};
use crate::domain::location::PathKey;
use crate::domain::material::{
    Evidence, NameEvidence, Resolution, RevHint, as_candidate, parse_folder_name,
};
use crate::domain::oid::HexPrefix;
use crate::domain::scan::Generation;
use crate::error::{AppError, AppResult, ErrorCode};

impl App {
    /// 列出项目旁边的普通目录并重新匹配。项目就是工作区根时，旁边的目录不在授权范围内。
    pub(super) async fn match_siblings_of(
        &self,
        project: &ProjectId,
        generation: &Generation,
    ) -> AppResult<()> {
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
        self.match_folders(&parent, &folders, generation).await
    }

    /// 匹配同一个上级目录下的项目与普通目录。
    ///
    /// 先按项目名边界精确匹配，再到各候选仓库里解析。多个仓库都能解析时各记一条候选，
    /// 不按名字长短或相似度替用户选择。
    pub(super) async fn match_folders(
        &self,
        parent: &PathKey,
        folders: &[FoundFolder],
        generation: &Generation,
    ) -> AppResult<()> {
        let roots = self.store.roots().await?;
        let all = self.store.projects().await?;
        let mut projects = Vec::new();
        let mut occupied: HashSet<PathKey> = all.iter().map(|item| item.key.clone()).collect();
        for project in all {
            for worktree in self.store.worktrees(&project.id).await? {
                occupied.insert(worktree.key);
            }
            let adjacent = project.key.parent().as_ref() == Some(parent);
            if adjacent && project.git_access == GitAccess::Allowed {
                // 读不到仓库的项目不参与本轮匹配，它已有的候选保持不变。
                if let Ok(scope) = self.git_scope(&project.id, None).await {
                    projects.push((project, scope.dir));
                }
            }
        }

        let mut checked: HashMap<ProjectId, Vec<PathKey>> = HashMap::new();
        let mut found: HashMap<ProjectId, Vec<FoundMaterial>> = HashMap::new();
        let mut resolver = Resolver::new(self);
        for folder in folders {
            if occupied.contains(&folder.key) {
                continue;
            }
            let Some(root) = containing(&roots, &folder.key) else {
                continue;
            };
            let evidence = resolver.evidence_for(&projects, folder.key.name()).await?;
            for (project, _) in &projects {
                checked
                    .entry(project.id.clone())
                    .or_default()
                    .push(folder.key.clone());
            }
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
        let writer = self.store.scan_writer(generation.clone());
        for (project, keys) in checked {
            let items = found.remove(&project).unwrap_or_default();
            writer.apply_materials(&project, keys, items).await?;
        }
        Ok(())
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
            if self
                .git
                .commits(&scope.dir, std::slice::from_ref(oid))
                .await?
                .is_empty()
            {
                return Err(AppError::new(
                    ErrorCode::UnknownRev,
                    "本地仓库里没有这个提交，请先选择另一个版本。",
                )
                .with("oid", oid.as_str()));
            }
            let link = self.store.link(project, material).await?;
            let roots = self.store.roots().await?;
            verify_in_roots(&roots, &link.key).await?;
        }
        Ok(self.store.review(project, material, seen, decision).await?)
    }

    pub(super) async fn resolve_prefix(
        &self,
        dir: &Path,
        prefix: &HexPrefix,
    ) -> GitResult<Resolution> {
        let objects = self.git.objects_with_prefix(dir, prefix).await?;
        Ok(Resolution::from_objects(&objects))
    }
}

/// 一轮匹配中重复出现的短号只查询一次。
struct Resolver<'a> {
    app: &'a App,
    cache: HashMap<(ProjectId, HexPrefix), Resolution>,
}

impl<'a> Resolver<'a> {
    fn new(app: &'a App) -> Self {
        Self {
            app,
            cache: HashMap::new(),
        }
    }

    async fn evidence_for(
        &mut self,
        projects: &[(Project, PathBuf)],
        folder: &str,
    ) -> AppResult<Vec<(ProjectId, Evidence)>> {
        let mut evidence = Vec::new();
        for (project, dir) in projects {
            let Some(NameEvidence { hint, .. }) = parse_folder_name(project.key.name(), folder)
            else {
                continue;
            };
            let resolution = match &hint {
                RevHint::Many(_) => Resolution::SeveralHints,
                RevHint::One { prefix, .. } => self.resolve(project, dir, prefix).await?,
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
        }
        Ok(evidence)
    }

    async fn resolve(
        &mut self,
        project: &Project,
        dir: &Path,
        prefix: &HexPrefix,
    ) -> AppResult<Resolution> {
        let key = (project.id.clone(), prefix.clone());
        if let Some(known) = self.cache.get(&key) {
            return Ok(known.clone());
        }
        let resolution = self.app.resolve_prefix(dir, prefix).await?;
        self.cache.insert(key, resolution.clone());
        Ok(resolution)
    }
}
