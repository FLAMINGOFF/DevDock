//! 在本地元数据里查找。不读取文件内容，也不运行 Git。

use serde::Serialize;
use ts_rs::TS;

use super::App;
use crate::domain::catalog::Catalog;
use crate::domain::ids::{MaterialId, ProjectId, WorktreeId};
use crate::domain::oid::{HexPrefix, Oid};
use crate::error::AppResult;

const MAX_HITS: usize = 50;

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SearchResults {
    pub hits: Vec<SearchHit>,
    /// 索引还在建立，或有目录、结果超出上限。
    pub incomplete: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum HitKind {
    Project,
    Worktree,
    Material,
    File,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SearchHit {
    pub kind: HitKind,
    pub project_id: ProjectId,
    pub project: String,
    pub worktree_id: Option<WorktreeId>,
    pub material_id: Option<MaterialId>,
    pub title: String,
    /// 命中的依据，例如短号、分支或所在目录。
    pub detail: String,
    pub exact: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Rank {
    Exact,
    Prefix,
    Contains,
}

struct Query {
    text: String,
    hex: Option<HexPrefix>,
}

impl App {
    pub async fn search(&self, text: &str) -> AppResult<SearchResults> {
        let query = Query {
            text: text.trim().to_lowercase(),
            hex: HexPrefix::parse(text.trim()),
        };
        if query.text.is_empty() {
            return Ok(SearchResults {
                hits: Vec::new(),
                incomplete: false,
            });
        }
        let catalog = self.store.catalog().await?;
        let (mut found, partial) = self.matches(&catalog, &query);
        found.sort_by_key(|(rank, hit)| (*rank, hit.kind));
        let overflow = found.len() > MAX_HITS;
        found.truncate(MAX_HITS);
        Ok(SearchResults {
            hits: found.into_iter().map(|(_, hit)| hit).collect(),
            incomplete: partial || overflow,
        })
    }

    fn matches(&self, catalog: &Catalog, query: &Query) -> (Vec<(Rank, SearchHit)>, bool) {
        let session = self.session.lock().unwrap();
        let index = &session.folders;
        let mut partial = !index.ready;
        let mut found = Vec::new();
        for project in catalog.projects.iter().filter(|project| !project.hidden) {
            let hit = |kind, title: &str, detail: String, rank: Rank| {
                (
                    rank,
                    SearchHit {
                        kind,
                        project_id: project.id.clone(),
                        project: project.name.clone(),
                        worktree_id: None,
                        material_id: None,
                        title: title.to_owned(),
                        detail,
                        exact: rank == Rank::Exact,
                    },
                )
            };
            let folder = project.key.name();
            if let Some(rank) = query.best([&project.name, folder]) {
                let detail = project.display_path.clone();
                found.push(hit(HitKind::Project, &project.name, detail, rank));
            }
            // 工作区之外的只能显示位置，找到了也打不开。
            let trees = catalog.worktrees_of(&project.id);
            for tree in trees.filter(|tree| catalog.covers(&tree.key)) {
                let branch = tree.branch.as_deref().unwrap_or("分离 HEAD");
                // 主工作树与项目同名，按名称只列项目。
                let own = (tree.key != project.key).then(|| tree.key.name());
                let named = query.best(own.into_iter().chain([branch]));
                let Some(rank) = named.or_else(|| query.commit(tree.head.as_ref(), "")) else {
                    continue;
                };
                let head = tree.head.as_ref().map_or("尚无提交", Oid::short);
                let (rank, mut item) = hit(
                    HitKind::Worktree,
                    tree.key.name(),
                    format!("{branch} · {head}"),
                    rank,
                );
                item.worktree_id = Some(tree.id.clone());
                found.push((rank, item));
            }
            for link in catalog.links_of(&project.id) {
                let name = link.key.name();
                let mut push = |kind, title: &str, detail: String, rank| {
                    let (rank, mut item) = hit(kind, title, detail, rank);
                    item.material_id = Some(link.material_id.clone());
                    found.push((rank, item));
                };
                let named = query.best([name]);
                if let Some(rank) = query.commit(link.oid.as_ref(), &link.hint).or(named) {
                    let known = link.oid.as_ref().map_or(&link.hint[..], Oid::short);
                    push(HitKind::Material, name, known.to_owned(), rank);
                }
                let Some(listing) = index.listings.get(&link.key) else {
                    continue;
                };
                partial |= listing.truncated;
                for file in listing.files() {
                    if let Some(rank) = query.best([&file.name[..]]) {
                        push(HitKind::File, &file.name, name.to_owned(), rank);
                    }
                }
            }
        }
        (found, partial)
    }
}

impl Query {
    fn best<'a>(&self, names: impl IntoIterator<Item = &'a str>) -> Option<Rank> {
        names.into_iter().filter_map(|name| self.rank(name)).min()
    }

    fn rank(&self, name: &str) -> Option<Rank> {
        let name = name.to_lowercase();
        // 不写扩展名也算精确匹配。
        let stem = name.rsplit_once('.').map_or(&name[..], |(stem, _)| stem);
        if name == self.text || stem == self.text {
            Some(Rank::Exact)
        } else if name.starts_with(&self.text) {
            Some(Rank::Prefix)
        } else {
            name.contains(&self.text).then_some(Rank::Contains)
        }
    }

    /// 按提交编号匹配。达到 7 位才算精确，更短的前缀很可能只是巧合。
    fn commit(&self, oid: Option<&Oid>, hint: &str) -> Option<Rank> {
        let hex = self.hex.as_ref()?.as_str();
        let matches = match oid {
            Some(oid) => oid.as_str().starts_with(hex),
            None => !hint.is_empty() && hint.to_ascii_lowercase().starts_with(hex),
        };
        matches.then_some(if hex.len() >= 7 {
            Rank::Exact
        } else {
            Rank::Prefix
        })
    }
}
