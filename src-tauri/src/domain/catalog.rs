//! 已登记对象：扫描根、项目、工作树、资料关联和书签。

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::ids::{BookmarkId, MaterialId, ProjectId, RootId, TaskId, WorktreeId};
use super::location::PathKey;
use super::marker::Marker;
use super::material::LinkState;
use super::oid::Oid;
use super::task::Task;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Root {
    pub id: RootId,
    pub key: PathKey,
    pub display_path: String,
    /// 最近一次完整扫描的时间。中途停止的，或者有目录没有读到的，都不更新它。
    pub scanned_ms: Option<i64>,
}

/// 是否允许运行只读 Git 查询。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
pub enum GitAccess {
    Ask,
    Allowed,
    Denied,
}

impl GitAccess {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::Allowed => "allowed",
            Self::Denied => "denied",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "ask" => Some(Self::Ask),
            "allowed" => Some(Self::Allowed),
            "denied" => Some(Self::Denied),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    pub id: ProjectId,
    pub root_id: RootId,
    pub key: PathKey,
    pub display_path: String,
    /// 显示名，用户可改。匹配资料时用目录名，不用它。
    pub name: String,
    pub pinned: bool,
    /// 最近一次由用户主动打开的时间。扫描不会改动它。
    pub last_opened_ms: Option<i64>,
    pub markers: Vec<Marker>,
    pub git_access: GitAccess,
    pub hidden: bool,
}

impl Project {
    fn settings(&self) -> ProjectSettings<'_> {
        ProjectSettings {
            name: &self.name,
            pinned: self.pinned,
            hidden: self.hidden,
            git_access: self.git_access,
        }
    }
}

/// 目录里的 `.git` 说明它现在属于哪个仓库。不运行 Git 就能得到。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Membership {
    /// 没有 `.git`，或只是别的仓库的子模块。
    None,
    /// 有 `.git`，但它指向的位置读不到，例如主仓库移动之后还没有修复。
    Unclear,
    /// 公共 Git 目录。同一仓库的所有工作树都相同。
    Repository(PathKey),
}

impl Membership {
    /// 能否断定目录不属于这个仓库。说不清时不下结论，由 Git 说明原因。
    pub fn excludes(&self, common_dir: &PathKey) -> bool {
        match self {
            Self::None => true,
            Self::Unclear => false,
            Self::Repository(actual) => !common_dir.same_place(actual),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Worktree {
    pub id: WorktreeId,
    pub project_id: ProjectId,
    pub key: PathKey,
    pub display_path: String,
    /// 分支与 HEAD 是上次核对时的缓存，展示时须带上 `checked_ms`。
    pub branch: Option<String>,
    pub head: Option<Oid>,
    pub checked_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaterialLink {
    pub material_id: MaterialId,
    pub project_id: ProjectId,
    pub root_id: RootId,
    pub key: PathKey,
    pub display_path: String,
    /// 目录名中的原始提示，不随解析结果改变。手工添加的资料没有提示，为空串。
    pub hint: String,
    pub oid: Option<Oid>,
    pub state: LinkState,
    /// 由用户手工添加，或者由用户指定过位置。重扫不会收回它。
    pub manual: bool,
}

impl MaterialLink {
    /// 用户在上面做过选择：确认、忽略，或者手工添加。其余的是可以随时重新得到的建议。
    pub fn is_decided(&self) -> bool {
        self.manual || self.state != LinkState::Candidate
    }

    /// 用户的决定：确认到哪个提交，或者忽略。还没有决定时为空。
    fn decision(&self) -> Option<(LinkState, Option<&Oid>)> {
        match self.state {
            LinkState::Candidate => None,
            LinkState::Confirmed => Some((self.state, self.oid.as_ref())),
            // 忽略的是这份资料，目录名里的编号解析到哪个提交并不影响。
            LinkState::Ignored => Some((self.state, None)),
        }
    }
}

/// 续做书签。保存的是当时的位置与版本，不随后来的变化更新。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Bookmark {
    pub id: BookmarkId,
    pub project_id: ProjectId,
    /// 为空代表项目根目录。
    pub worktree_id: Option<WorktreeId>,
    pub cwd_display_path: String,
    pub material: Option<BookmarkedMaterial>,
    pub task: Option<BookmarkedTask>,
    pub head: Option<Oid>,
    pub note: String,
    pub saved_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BookmarkedMaterial {
    pub id: MaterialId,
    pub display_path: String,
    pub oid: Option<Oid>,
    /// 资料目录内的文件，`/` 分隔。
    pub relpath: Option<String>,
}

/// 保存书签时的任务版本。恢复时任务可能已经改过。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BookmarkedTask {
    pub id: TaskId,
    pub revision: u32,
}

/// 包含该位置的最深一层工作区。
pub fn containing<'a>(
    roots: impl IntoIterator<Item = &'a Root>,
    key: &PathKey,
) -> Option<&'a Root> {
    roots
        .into_iter()
        .filter(|root| root.key.contains(key))
        .max_by_key(|root| root.key.as_str().len())
}

/// 移除一个工作区会带走什么。确认前的预览和实际删除都按它计算，两边总是一致。
///
/// 工作区可以互相嵌套，项目也可以引用其他工作区里的资料，所以项目和资料要分别判断。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Removal {
    /// 仍位于其他工作区内的项目和资料，改挂到那个工作区。
    pub rehomed_projects: Vec<(ProjectId, RootId)>,
    pub rehomed_materials: Vec<(MaterialId, RootId)>,
    /// 随工作区一起移除的项目和资料。
    pub projects: HashSet<ProjectId>,
    pub materials: HashSet<MaterialId>,
}

impl Removal {
    /// 关联的任何一头被移除，关联就不在了。
    pub fn takes(&self, link: &MaterialLink) -> bool {
        self.projects.contains(&link.project_id) || self.materials.contains(&link.material_id)
    }

    /// 书签本身保留，但它引用的资料不在了。
    pub fn detaches(&self, bookmark: &Bookmark) -> bool {
        let material = bookmark.material.as_ref();
        !self.projects.contains(&bookmark.project_id)
            && material.is_some_and(|material| self.materials.contains(&material.id))
    }
}

/// 移除工作区会让用户失去的记录。预览里的数量和确认时核对的指纹都由它得出。
///
/// 每一项都带着用户能改的内容，所以增减记录和改动其中一条，得到的都是另一份清单。随时可以重新
/// 得到的内容不算，例如没有处理过的资料建议。
#[derive(Debug, PartialEq, Eq, Hash)]
pub struct Losses<'a> {
    pub projects: BTreeMap<&'a ProjectId, ProjectSettings<'a>>,
    /// 任务和它现在的版本。
    pub tasks: BTreeMap<&'a TaskId, u32>,
    pub bookmarks: BTreeMap<&'a BookmarkId, &'a Bookmark>,
    /// 用户确认、忽略或手工添加过的资料关联。
    pub reviews: BTreeMap<(&'a ProjectId, &'a MaterialId), (LinkState, bool, Option<&'a Oid>)>,
    /// 会保留下来、但不再带着资料和文件的书签。
    pub detached: BTreeMap<&'a BookmarkId, &'a Bookmark>,
}

/// 用户在项目上做过的设置。
#[derive(Debug, PartialEq, Eq, Hash)]
pub struct ProjectSettings<'a> {
    pub name: &'a str,
    pub pinned: bool,
    pub hidden: bool,
    pub git_access: GitAccess,
}

/// 某一时刻的全部登记内容，各部分来自同一个事务。
#[derive(Debug, Clone, Default)]
pub struct Catalog {
    pub roots: Vec<Root>,
    pub projects: Vec<Project>,
    pub worktrees: Vec<Worktree>,
    pub links: Vec<MaterialLink>,
    pub tasks: Vec<Task>,
    /// 最近保存的在前。
    pub bookmarks: Vec<Bookmark>,
}

impl Catalog {
    pub fn root(&self, id: &RootId) -> Option<&Root> {
        self.roots.iter().find(|root| &root.id == id)
    }

    /// 移除工作区 `id` 会带走什么。
    pub fn removal(&self, id: &RootId) -> Removal {
        let others = || self.roots.iter().filter(|root| &root.id != id);
        let home = |key| containing(others(), key).map(|root| root.id.clone());
        let mut removal = Removal::default();
        for project in self.projects.iter().filter(|item| &item.root_id == id) {
            match home(&project.key) {
                Some(root) => removal.rehomed_projects.push((project.id.clone(), root)),
                None => {
                    removal.projects.insert(project.id.clone());
                }
            }
        }
        for link in self.links.iter().filter(|item| &item.root_id == id) {
            let material = link.material_id.clone();
            match home(&link.key) {
                Some(root) => removal.rehomed_materials.push((material, root)),
                None => {
                    removal.materials.insert(material);
                }
            }
        }
        // 同一份资料可能和几个项目都有关联。
        removal.rehomed_materials.sort_unstable();
        removal.rehomed_materials.dedup();
        removal
    }

    /// `removal` 会让用户失去哪些记录。
    pub fn losses(&self, removal: &Removal) -> Losses<'_> {
        let gone = |project: &ProjectId| removal.projects.contains(project);
        let projects = self.projects.iter().filter(|item| gone(&item.id));
        let tasks = self.tasks.iter().filter(|item| gone(&item.project_id));
        let (bookmarks, links) = (self.bookmarks.iter(), self.links.iter());
        Losses {
            projects: projects.map(|item| (&item.id, item.settings())).collect(),
            tasks: tasks.map(|item| (&item.id, item.revision)).collect(),
            bookmarks: bookmarks
                .clone()
                .filter(|item| gone(&item.project_id))
                .map(|item| (&item.id, item))
                .collect(),
            reviews: links
                .filter(|link| link.is_decided() && removal.takes(link))
                .map(|link| {
                    let id = (&link.project_id, &link.material_id);
                    (id, (link.state, link.manual, link.oid.as_ref()))
                })
                .collect(),
            detached: bookmarks
                .filter(|item| removal.detaches(item))
                .map(|item| (&item.id, item))
                .collect(),
        }
    }

    /// 几条资料关联要合成一条，用户的决定却互相矛盾的资料。只能留下一个决定，所以这时不能合并。
    ///
    /// `place` 给出每条关联在合并之后属于哪个项目、指向哪个目录。返回给用户看的名称，没有矛盾时为空。
    pub fn contradictions<'a>(
        &'a self,
        place: impl Fn(&'a MaterialLink) -> (&'a ProjectId, &'a PathKey),
    ) -> Option<String> {
        let mut decisions = HashMap::new();
        let mut folders = BTreeSet::new();
        for link in &self.links {
            if let Some(decision) = link.decision() {
                let place = place(link);
                if *decisions.entry(place).or_insert(decision) != decision {
                    folders.insert(place.1);
                }
            }
        }
        let first = folders.first()?.name();
        Some(match folders.len() {
            1 => format!("「{first}」"),
            count => format!("「{first}」等 {count} 份资料"),
        })
    }

    pub fn project(&self, id: &ProjectId) -> Option<&Project> {
        self.projects.iter().find(|project| &project.id == id)
    }

    /// 哪个项目登记着这个目录：目录就是项目本身，或是它的一棵工作树。
    pub fn occupant(&self, key: &PathKey) -> Option<&Project> {
        let project = self.projects.iter().find(|item| &item.key == key);
        project.or_else(|| {
            let tree = self.worktrees.iter().find(|item| &item.key == key)?;
            self.project(&tree.project_id)
        })
    }

    /// 记录绑定的目录现在在哪里。没有指定工作树时为项目根目录。
    pub fn directory(
        &self,
        project: &ProjectId,
        worktree: Option<&WorktreeId>,
    ) -> Option<(&PathKey, &str)> {
        match worktree {
            None => self
                .project(project)
                .map(|project| (&project.key, &project.display_path[..])),
            Some(id) => self
                .worktrees
                .iter()
                .find(|tree| &tree.id == id && &tree.project_id == project)
                .map(|tree| (&tree.key, &tree.display_path[..])),
        }
    }

    /// 这个位置在不在某个工作区里。不在的只能显示出来，不能访问。
    pub fn covers(&self, key: &PathKey) -> bool {
        containing(&self.roots, key).is_some()
    }

    /// 登记过的全部工作树。所在的工作区移除之后，还有任务或书签绑定着的记录会留下来，所以其中可能有
    /// 不在任何工作区里的。
    pub fn worktrees_of<'a>(&'a self, id: &'a ProjectId) -> impl Iterator<Item = &'a Worktree> {
        self.worktrees
            .iter()
            .filter(move |item| &item.project_id == id)
    }

    pub fn bookmark(&self, id: &BookmarkId) -> Option<&Bookmark> {
        self.bookmarks.iter().find(|item| &item.id == id)
    }

    pub fn task(&self, id: &TaskId) -> Option<&Task> {
        self.tasks.iter().find(|task| &task.id == id)
    }

    pub fn links_of<'a>(&'a self, id: &'a ProjectId) -> impl Iterator<Item = &'a MaterialLink> {
        self.links.iter().filter(move |item| &item.project_id == id)
    }

    /// 登记过的全部目录。
    pub fn places(&self) -> impl Iterator<Item = &PathKey> {
        let roots = self.roots.iter().map(|item| &item.key);
        let projects = self.projects.iter().map(|item| &item.key);
        let worktrees = self.worktrees.iter().map(|item| &item.key);
        let links = self.links.iter().map(|item| &item.key);
        roots.chain(projects).chain(worktrees).chain(links)
    }

    /// 一个项目登记过的目录。
    pub fn places_of<'a>(&'a self, id: &'a ProjectId) -> impl Iterator<Item = &'a PathKey> {
        let project = self.project(id).map(|item| &item.key);
        let worktrees = self.worktrees_of(id).map(|item| &item.key);
        let links = self.links_of(id).map(|item| &item.key);
        project.into_iter().chain(worktrees).chain(links)
    }
}
