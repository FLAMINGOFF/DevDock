//! 扫描根、项目、仓库与工作树。

use rusqlite::{OptionalExtension, Row, Transaction, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

use super::{
    ProjectStore, ScanWriter, StoreError, StoreResult, bookmarks, materials, relocate, tasks,
};
use crate::domain::catalog::{Catalog, GitAccess, Membership, Project, Root, Worktree};
use crate::domain::fingerprint::Fingerprint;
use crate::domain::ids::{ProjectId, RepositoryId, RootId, WorktreeId};
use crate::domain::location::PathKey;
use crate::domain::marker::Marker;
use crate::domain::oid::Oid;
use crate::domain::scan::{Reading, Subject};

/// 扫描发现的项目目录。
#[derive(Debug, Clone)]
pub struct NewProject {
    pub key: PathKey,
    pub display_path: String,
    pub markers: Vec<Marker>,
    pub membership: Membership,
}

/// 登记一个目录的结果。
#[derive(Debug, Clone)]
pub enum Registration {
    Project(Project),
    /// 它是某个已登记仓库的工作树，归在那个项目下。
    Worktree,
    /// 这里原来是 `project` 的工作树，现在换成了别的内容，但还有任务或书签绑定着它。
    Held {
        project: String,
    },
}

/// 由 Git 核实过的仓库信息。
#[derive(Debug, Clone)]
pub struct FoundRepository {
    pub common_dir: PathKey,
    /// 已核实存在、并且位于授权根内的工作树。
    pub worktrees: Vec<FoundWorktree>,
    /// Git 仍登记、但目录暂时无法核实的位置。已有记录保持不动。
    pub unverified: Vec<PathKey>,
}

#[derive(Debug, Clone)]
pub struct FoundWorktree {
    pub key: PathKey,
    pub display_path: String,
    pub branch: Option<String>,
    pub head: Option<Oid>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RepositoryOutcome {
    Applied {
        /// 仓库最终归属的项目。若同一仓库已登记在别的项目下，会和传入的编号不同。
        project_id: ProjectId,
        held: Vec<HeldWorktree>,
    },
    /// 已经写入过更晚开始的读取，这份结果没有使用。`project_id` 是现在的归属。
    Outdated { project_id: ProjectId },
}

/// 属于这个仓库，但仍登记在另一个项目里的工作树。那个项目有自己的记录，要由用户处理。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct HeldWorktree {
    pub path: String,
    pub project_id: ProjectId,
    pub project: String,
}

/// 用户对项目卡片的修改。为空的项保持不变。
#[derive(Debug, Clone, Default, Deserialize, TS)]
#[serde(default)]
#[ts(optional_fields)]
pub struct ProjectEdit {
    pub name: Option<String>,
    pub pinned: Option<bool>,
    pub hidden: Option<bool>,
}

impl ProjectStore {
    /// 一次读出全部登记内容。
    pub async fn catalog(&self) -> StoreResult<Catalog> {
        self.read(catalog).await
    }

    pub async fn roots(&self) -> StoreResult<Vec<Root>> {
        self.read(roots).await
    }

    pub async fn root(&self, id: &RootId) -> StoreResult<Root> {
        let id = id.clone();
        self.read(move |tx| {
            tx.query_row(
                "SELECT id, path_key, display_path, scanned_ms FROM roots WHERE id = ?1",
                [id.as_str()],
                root_from_row,
            )
            .optional()?
            .ok_or(StoreError::NotFound("工作区"))
        })
        .await
    }

    /// 重复添加同一目录时返回已有的根。
    pub async fn add_root(&self, key: &PathKey, display_path: &str) -> StoreResult<Root> {
        let (key, display_path) = (key.clone(), display_path.to_owned());
        self.write(move |tx| {
            tx.execute(
                "INSERT INTO roots (id, path_key, display_path) VALUES (?1, ?2, ?3)
                 ON CONFLICT(path_key) DO NOTHING",
                params![RootId::new().as_str(), key.as_str(), display_path],
            )?;
            Ok(tx.query_row(
                "SELECT id, path_key, display_path, scanned_ms FROM roots WHERE path_key = ?1",
                [key.as_str()],
                root_from_row,
            )?)
        })
        .await
    }

    /// 从列表移除一个工作区及其全部记录，范围见 [`Catalog::removal`]。磁盘上的文件不受影响。
    ///
    /// 核对和删除在同一个事务里：会失去的记录和 `seen` 不一致时拒绝，什么也不改。
    pub async fn remove_root(&self, id: &RootId, seen: Fingerprint) -> StoreResult<()> {
        let id = id.clone();
        self.write(move |tx| remove_root(tx, &id, &seen)).await
    }

    pub async fn projects(&self) -> StoreResult<Vec<Project>> {
        self.read(projects).await
    }

    pub async fn project(&self, id: &ProjectId) -> StoreResult<Project> {
        let id = id.clone();
        self.read(move |tx| project(tx, &id)).await
    }

    /// 用户手工登记的目录。`reading` 是读取目录内容之前领取的序号。
    pub async fn register_project(
        &self,
        root: &RootId,
        item: NewProject,
        reading: &Reading,
    ) -> StoreResult<Project> {
        let (root, reading) = (root.clone(), reading.clone());
        self.write(move |tx| {
            let found = match upsert_project(tx, &root, &item, &reading)? {
                Registration::Project(found) => found,
                Registration::Worktree => {
                    return Err(StoreError::Conflict(
                        "这个目录是某个仓库的工作树，已归入对应项目。",
                    ));
                }
                Registration::Held { .. } => {
                    return Err(StoreError::Conflict(
                        "这里原来是某个项目的工作树，还有任务或书签绑定着它。请先删除或改绑它们。",
                    ));
                }
            };
            tx.execute(
                "UPDATE projects SET hidden = 0 WHERE id = ?1",
                [found.id.as_str()],
            )?;
            project(tx, &found.id)
        })
        .await
    }

    pub async fn edit_project(&self, id: &ProjectId, edit: ProjectEdit) -> StoreResult<()> {
        let id = id.clone();
        self.write(move |tx| {
            let changed = tx.execute(
                "UPDATE projects SET name = coalesce(?2, name), pinned = coalesce(?3, pinned),
                   hidden = coalesce(?4, hidden) WHERE id = ?1",
                params![id.as_str(), edit.name, edit.pinned, edit.hidden],
            )?;
            require_one(changed, "项目")
        })
        .await
    }

    /// 记录用户主动打开项目的时间和次序。
    pub async fn touch_project(&self, id: &ProjectId, at_ms: i64) -> StoreResult<()> {
        let id = id.clone();
        self.write(move |tx| {
            let changed = tx.execute(
                "UPDATE projects SET last_opened_ms = ?2,
                   last_opened_seq = (SELECT max(last_opened_seq) + 1 FROM projects)
                 WHERE id = ?1",
                params![id.as_str(), at_ms],
            )?;
            require_one(changed, "项目")
        })
        .await
    }

    pub async fn set_git_access(&self, id: &ProjectId, access: GitAccess) -> StoreResult<()> {
        let id = id.clone();
        self.write(move |tx| {
            let changed = tx.execute(
                "UPDATE projects SET git_access = ?2 WHERE id = ?1",
                params![id.as_str(), access.as_str()],
            )?;
            require_one(changed, "项目")
        })
        .await
    }

    /// 目录只改了大小写，把登记过的位置都改成现在的写法。编号和绑定在上面的记录不变。
    ///
    /// `renamed` 的每一项依次是登记的写法和磁盘现在的写法。
    pub async fn follow_case(&self, renamed: Vec<(PathKey, PathKey)>) -> StoreResult<()> {
        self.write(move |tx| {
            // 只有最接近的一项能说明这个位置现在怎样写。
            let now = |key: &PathKey| {
                let closest = renamed
                    .iter()
                    .max_by_key(|(old, _)| key.shared_levels(old))?;
                let now = key.recased(&closest.0, &closest.1);
                (now != *key).then_some(now)
            };
            // 两种写法都登记过时保留原样，由下一次核对清理。
            for table in ["roots", "projects", "worktrees", "materials"] {
                let select = format!("SELECT id, path_key, display_path FROM {table}");
                let update = format!(
                    "UPDATE OR IGNORE {table} SET path_key = ?2, display_path = ?3 WHERE id = ?1"
                );
                for (id, key, shown) in collect(tx, &select, [], place_from_row)? {
                    if let Some(now) = now(&key) {
                        let shown = now.shown_like(&shown, &key);
                        tx.execute(&update, [&id[..], now.as_str(), &shown[..]])?;
                    }
                }
            }
            let select = "SELECT id, common_dir_key, common_dir_key FROM repositories";
            for (id, key, _) in collect(tx, select, [], place_from_row)? {
                if let Some(now) = now(&key) {
                    tx.execute(
                        "UPDATE OR IGNORE repositories SET common_dir_key = ?2 WHERE id = ?1",
                        [&id[..], now.as_str()],
                    )?;
                }
            }
            Ok(())
        })
        .await
    }

    /// 项目登记的公共 Git 目录。还没有核实过仓库时为空。
    pub async fn common_dir(&self, project: &ProjectId) -> StoreResult<Option<PathKey>> {
        let project = project.clone();
        self.read(move |tx| {
            Ok(tx
                .query_row(
                    "SELECT common_dir_key FROM repositories WHERE project_id = ?1",
                    [project.as_str()],
                    |row| row.get(0),
                )
                .optional()?
                .map(PathKey::from_stored))
        })
        .await
    }

    /// 全部核实过的仓库，各自的公共 Git 目录和归属的项目。
    pub async fn common_dirs(&self) -> StoreResult<Vec<(PathKey, ProjectId)>> {
        self.read(|tx| {
            collect(
                tx,
                "SELECT common_dir_key, project_id FROM repositories",
                [],
                |row| {
                    let common_dir = PathKey::from_stored(row.get(0)?);
                    Ok((common_dir, ProjectId::from(row.get::<_, String>(1)?)))
                },
            )
        })
        .await
    }

    pub async fn worktrees(&self, project: &ProjectId) -> StoreResult<Vec<Worktree>> {
        let project = project.clone();
        self.read(move |tx| worktrees(tx, &project)).await
    }

    pub async fn worktree(&self, id: &WorktreeId) -> StoreResult<Worktree> {
        let id = id.clone();
        self.read(move |tx| {
            tx.query_row(
                &format!("{SELECT_WORKTREE} WHERE id = ?1"),
                [id.as_str()],
                worktree_from_row,
            )
            .optional()?
            .ok_or(StoreError::NotFound("工作树"))
        })
        .await
    }

    /// 更新一棵工作树的分支与 HEAD。`reading` 是查询之前领取的序号。
    pub async fn refresh_worktree(
        &self,
        id: &WorktreeId,
        branch: Option<String>,
        head: Option<Oid>,
        checked_ms: i64,
        reading: &Reading,
    ) -> StoreResult<()> {
        let (id, reading) = (id.clone(), reading.clone());
        self.write(move |tx| {
            let (branch, head) = (branch.as_deref(), head.as_ref());
            refresh_worktree(tx, &id, branch, head, checked_ms, &reading)?;
            reading.record([Subject::Worktree(id)]);
            Ok(())
        })
        .await
    }
}

impl ScanWriter<'_> {
    /// 写入一批发现结果，逐个返回登记的结果。
    ///
    /// 只刷新证据，不改动显示名、固定、隐藏和许可。已知是某个仓库工作树的目录不会另建项目。
    pub async fn apply_projects(
        &self,
        root: &RootId,
        found: Vec<NewProject>,
    ) -> StoreResult<Vec<Registration>> {
        let root = root.clone();
        self.write(move |tx, reading| {
            found
                .iter()
                .map(|item| upsert_project(tx, &root, item, reading))
                .collect()
        })
        .await
    }

    /// 登记仓库与工作树。公共目录相同的归为一个仓库，独立克隆的公共目录不同，因此分开。
    ///
    /// `rebind` 表示用户刚刚重新许可，允许该项目改为指向另一个仓库。同一个仓库或项目已经按更晚的
    /// 读取更新过时，什么也不写，也不清理。
    pub async fn apply_repository(
        &self,
        project: &ProjectId,
        found: FoundRepository,
        rebind: bool,
        checked_ms: i64,
    ) -> StoreResult<RepositoryOutcome> {
        let project = project.clone();
        self.write(move |tx, reading| {
            apply_repository(tx, &project, &found, rebind, checked_ms, reading)
        })
        .await
    }

    /// 记下这一轮完整扫描的时间。
    pub async fn finish_scan(&self, root: &RootId, at_ms: i64) -> StoreResult<()> {
        let root = root.clone();
        self.write(move |tx, _| {
            tx.execute(
                "UPDATE roots SET scanned_ms = ?2 WHERE id = ?1",
                params![root.as_str(), at_ms],
            )?;
            Ok(())
        })
        .await
    }
}

const SELECT_PROJECT: &str = "SELECT id, root_id, path_key, display_path, name, pinned,
    last_opened_ms, markers_json, git_access, hidden FROM projects";
const SELECT_WORKTREE: &str = "SELECT id, project_id, path_key, display_path, branch,
    head_oid, checked_ms FROM worktrees";

pub(super) fn catalog(tx: &Transaction<'_>) -> StoreResult<Catalog> {
    Ok(Catalog {
        roots: roots(tx)?,
        projects: projects(tx)?,
        worktrees: all_worktrees(tx)?,
        links: materials::all(tx)?,
        tasks: tasks::all(tx)?,
        bookmarks: bookmarks::all(tx)?,
    })
}

fn roots(tx: &Transaction<'_>) -> StoreResult<Vec<Root>> {
    collect(
        tx,
        "SELECT id, path_key, display_path, scanned_ms FROM roots ORDER BY display_path",
        [],
        root_from_row,
    )
}

/// 固定的在前，其余最后打开的在前，没有主动打开过的排在最后。扫描不影响排序。
fn projects(tx: &Transaction<'_>) -> StoreResult<Vec<Project>> {
    collect(
        tx,
        &format!(
            "{SELECT_PROJECT} ORDER BY pinned DESC, last_opened_seq DESC,
             name COLLATE NOCASE, id"
        ),
        [],
        project_from_row,
    )
}

fn all_worktrees(tx: &Transaction<'_>) -> StoreResult<Vec<Worktree>> {
    collect(
        tx,
        "SELECT w.id, w.project_id, w.path_key, w.display_path, w.branch, w.head_oid,
           w.checked_ms FROM worktrees w JOIN projects p ON p.id = w.project_id
         ORDER BY w.path_key <> p.path_key, w.path_key",
        [],
        worktree_from_row,
    )
}

fn remove_root(tx: &Transaction<'_>, id: &RootId, seen: &Fingerprint) -> StoreResult<()> {
    let catalog = catalog(tx)?;
    if catalog.root(id).is_none() {
        return Err(StoreError::NotFound("工作区"));
    }
    let removal = catalog.removal(id);
    if Fingerprint::of(&catalog.losses(&removal)) != *seen {
        return Err(StoreError::Stale);
    }
    // 先改挂要留下的。之后仍挂在这个工作区的，就是要移除的。
    for (project, root) in &removal.rehomed_projects {
        tx.execute(
            "UPDATE projects SET root_id = ?2 WHERE id = ?1",
            [project.as_str(), root.as_str()],
        )?;
    }
    for (material, root) in &removal.rehomed_materials {
        tx.execute(
            "UPDATE materials SET root_id = ?2 WHERE id = ?1",
            [material.as_str(), root.as_str()],
        )?;
    }
    let id = id.as_str();
    let projects = "SELECT id FROM projects WHERE root_id = ?1";
    tasks::require_idle(tx, &format!("project_id IN ({projects})"), id)?;
    let materials = "SELECT id FROM materials WHERE root_id = ?1";
    for statement in [
        format!("DELETE FROM runs WHERE project_id IN ({projects})"),
        format!("DELETE FROM bookmarks WHERE project_id IN ({projects})"),
        format!("DELETE FROM tasks WHERE project_id IN ({projects})"),
        // 其他工作区的项目可能引用了这里的资料，书签其余部分保留。
        format!(
            "UPDATE bookmarks SET material_id = NULL, material_display_path = NULL,
               material_oid = NULL, material_relpath = NULL WHERE material_id IN ({materials})"
        ),
        format!(
            "DELETE FROM material_links
             WHERE project_id IN ({projects}) OR material_id IN ({materials})"
        ),
        "DELETE FROM materials WHERE root_id = ?1
           OR id NOT IN (SELECT material_id FROM material_links)"
            .to_owned(),
        format!("DELETE FROM worktrees WHERE project_id IN ({projects})"),
        format!("DELETE FROM repositories WHERE project_id IN ({projects})"),
        "DELETE FROM projects WHERE root_id = ?1".to_owned(),
    ] {
        tx.execute(&statement, [id])?;
    }
    tx.execute("DELETE FROM roots WHERE id = ?1", [id])?;
    Ok(())
}

fn upsert_project(
    tx: &Transaction<'_>,
    root: &RootId,
    item: &NewProject,
    reading: &Reading,
) -> StoreResult<Registration> {
    let recorded: Option<(String, String, String)> = tx
        .query_row(
            "SELECT w.id, p.name, r.common_dir_key FROM worktrees w
             JOIN projects p ON p.id = w.project_id
             JOIN repositories r ON r.project_id = w.project_id
             WHERE w.path_key = ?1 AND p.path_key <> ?1",
            [item.key.as_str()],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    if let Some((worktree, project, common_dir)) = recorded {
        let common_dir = PathKey::from_stored(common_dir);
        // 枚举目录之后才登记的工作树，以后来核实的为准。
        let excluded = item.membership.excludes(&common_dir)
            && !reading.is_outdated(&[Subject::Repository(common_dir)]);
        if !excluded {
            return Ok(Registration::Worktree);
        }
        if !drop_worktree(tx, &worktree)? {
            return Ok(Registration::Held { project });
        }
    }
    let markers = serde_json::to_string(&item.markers).expect("标记总能序列化");
    tx.execute(
        "INSERT INTO projects (id, root_id, path_key, display_path, name, markers_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(path_key) DO UPDATE SET markers_json = excluded.markers_json",
        params![
            ProjectId::new().as_str(),
            root.as_str(),
            item.key.as_str(),
            item.display_path,
            item.key.name(),
            markers,
        ],
    )?;
    materials::withdraw(tx, &item.key, None)?;
    Ok(Registration::Project(tx.query_row(
        &format!("{SELECT_PROJECT} WHERE path_key = ?1"),
        [item.key.as_str()],
        project_from_row,
    )?))
}

fn apply_repository(
    tx: &Transaction<'_>,
    project_id: &ProjectId,
    found: &FoundRepository,
    rebind: bool,
    checked_ms: i64,
    reading: &Reading,
) -> StoreResult<RepositoryOutcome> {
    let owner: Option<String> = tx
        .query_row(
            "SELECT project_id FROM repositories WHERE common_dir_key = ?1",
            [found.common_dir.as_str()],
            |row| row.get(0),
        )
        .optional()?;
    let owner = owner.map(ProjectId::from);
    let repository = Subject::Repository(found.common_dir.clone());
    if reading.is_outdated(&[repository.clone(), Subject::Project(project_id.clone())]) {
        // 项目可能已经并入仓库归属的那一个。
        let current = match (project(tx, project_id), owner) {
            (Err(StoreError::NotFound(_)), Some(owner)) => owner,
            (current, _) => current?.id,
        };
        return Ok(RepositoryOutcome::Outdated {
            project_id: current,
        });
    }
    let current = project(tx, project_id)?;
    if current.git_access != GitAccess::Allowed {
        return Err(StoreError::NotAllowed);
    }
    let registered: Option<String> = tx
        .query_row(
            "SELECT common_dir_key FROM repositories WHERE project_id = ?1",
            [project_id.as_str()],
            |row| row.get(0),
        )
        .optional()?;
    let owner = match (owner, registered) {
        (Some(owner), None) => owner,
        (Some(owner), Some(_)) if &owner == project_id => owner,
        // 目录换成了另一个项目的工作树，用户确认之后连同记录一起并过去。
        (Some(owner), Some(_)) if rebind => {
            let records = catalog(tx)?;
            let contradictions = records.contradictions(|link| {
                let merged = &link.project_id == project_id;
                (if merged { &owner } else { &link.project_id }, &link.key)
            });
            if let Some(materials) = contradictions {
                return Err(StoreError::Contradiction(materials));
            }
            let own = worktrees(tx, project_id)?
                .into_iter()
                .find(|tree| tree.key == current.key)
                .map(|tree| tree.id);
            relocate::absorb_repository(tx, project_id, &owner, None)?;
            absorb_card(tx, project_id, &owner, own.as_ref())?;
            owner
        }
        (None, None) => {
            tx.execute(
                "INSERT INTO repositories (id, project_id, common_dir_key) VALUES (?1, ?2, ?3)",
                params![
                    RepositoryId::new().as_str(),
                    project_id.as_str(),
                    found.common_dir.as_str()
                ],
            )?;
            project_id.clone()
        }
        (None, Some(_)) if rebind => {
            tx.execute(
                "UPDATE repositories SET common_dir_key = ?2 WHERE project_id = ?1",
                params![project_id.as_str(), found.common_dir.as_str()],
            )?;
            project_id.clone()
        }
        _ => return Err(StoreError::RepositoryChanged),
    };

    if &owner != project_id {
        tx.execute(
            "UPDATE projects SET git_access = 'allowed' WHERE id = ?1",
            [owner.as_str()],
        )?;
    }
    let mut subjects = vec![
        repository,
        Subject::Project(project_id.clone()),
        Subject::Project(owner.clone()),
    ];
    let mut held = Vec::new();
    for item in &found.worktrees {
        let id = match upsert_worktree(tx, &owner, item, checked_ms, reading)? {
            Placed::Here(id) => id,
            Placed::Held(holder) => {
                held.push(holder);
                continue;
            }
            Placed::Elsewhere => continue,
        };
        subjects.push(Subject::Worktree(id.clone()));
        // 授权前各自登记的目录，核实后发现是同一仓库的工作树，把用户数据并过来。
        let other: Option<String> = tx
            .query_row(
                "SELECT p.id FROM projects p WHERE p.path_key = ?1 AND p.id <> ?2
                 AND NOT EXISTS (SELECT 1 FROM repositories r WHERE r.project_id = p.id)",
                params![item.key.as_str(), owner.as_str()],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(other) = other.map(ProjectId::from) {
            absorb_card(tx, &other, &owner, Some(&id))?;
        }
    }
    prune_worktrees(tx, &owner, found)?;
    reading.record(subjects);
    Ok(RepositoryOutcome::Applied {
        project_id: owner,
        held,
    })
}

/// 一棵工作树登记在哪里。
enum Placed {
    Here(WorktreeId),
    /// 登记在另一个项目下，又不能直接让出。
    Held(HeldWorktree),
    /// 更晚的读取已经把它归到另一个仓库。
    Elsewhere,
}

fn upsert_worktree(
    tx: &Transaction<'_>,
    project: &ProjectId,
    item: &FoundWorktree,
    checked_ms: i64,
    reading: &Reading,
) -> StoreResult<Placed> {
    // 已经核实是工作树，旧的资料建议不再成立。
    materials::withdraw(tx, &item.key, None)?;
    let head = item.head.as_ref().map(Oid::as_str);
    let existing: Option<String> = tx
        .query_row(
            "SELECT id FROM worktrees WHERE path_key = ?1 AND project_id = ?2",
            [item.key.as_str(), project.as_str()],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(id) = existing.map(WorktreeId::from) {
        let branch = item.branch.as_deref();
        refresh_worktree(tx, &id, branch, item.head.as_ref(), checked_ms, reading)?;
        return Ok(Placed::Here(id));
    }
    let stale: Option<(String, bool, String, HeldWorktree)> = tx
        .query_row(
            "SELECT w.id, p.path_key = w.path_key, r.common_dir_key, p.id, p.name
             FROM worktrees w JOIN projects p ON p.id = w.project_id
             JOIN repositories r ON r.project_id = w.project_id WHERE w.path_key = ?1",
            [item.key.as_str()],
            |row| {
                let holder = HeldWorktree {
                    path: item.display_path.clone(),
                    project_id: ProjectId::from(row.get::<_, String>(3)?),
                    project: row.get(4)?,
                };
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, holder))
            },
        )
        .optional()?;
    if let Some((id, own_folder, common_dir, holder)) = stale {
        if own_folder {
            return Ok(Placed::Held(holder));
        }
        if reading.is_outdated(&[Subject::Repository(PathKey::from_stored(common_dir))]) {
            return Ok(Placed::Elsewhere);
        }
        if !drop_worktree(tx, &id)? {
            return Ok(Placed::Held(holder));
        }
    }
    let id = WorktreeId::new();
    tx.execute(
        "INSERT INTO worktrees
           (id, project_id, path_key, display_path, branch, head_oid, checked_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            id.as_str(),
            project.as_str(),
            item.key.as_str(),
            item.display_path,
            item.branch,
            head,
            checked_ms
        ],
    )?;
    Ok(Placed::Here(id))
}

/// 较早开始的核对可能较晚写入，不能盖掉更新的结果。
fn refresh_worktree(
    tx: &Transaction<'_>,
    id: &WorktreeId,
    branch: Option<&str>,
    head: Option<&Oid>,
    checked_ms: i64,
    reading: &Reading,
) -> StoreResult<()> {
    if reading.is_outdated(&[Subject::Worktree(id.clone())]) {
        return Ok(());
    }
    tx.execute(
        "UPDATE worktrees SET branch = ?2, head_oid = ?3, checked_ms = ?4 WHERE id = ?1",
        params![id.as_str(), branch, head.map(Oid::as_str), checked_ms],
    )?;
    Ok(())
}

/// Git 已不再登记、也没有任何用户数据引用的工作树可以清掉，其余保留以便提示用户。
fn prune_worktrees(
    tx: &Transaction<'_>,
    project: &ProjectId,
    found: &FoundRepository,
) -> StoreResult<()> {
    for item in worktrees(tx, project)? {
        let registered = found
            .worktrees
            .iter()
            .any(|current| current.key == item.key)
            || found.unverified.contains(&item.key);
        if !registered {
            drop_worktree(tx, item.id.as_str())?;
        }
    }
    Ok(())
}

/// 清掉一条过时的工作树记录。还有任务、书签或正在进行的运行绑定着它时不动，返回假。
fn drop_worktree(tx: &Transaction<'_>, id: &str) -> StoreResult<bool> {
    let bound: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM tasks WHERE worktree_id = ?1)
           OR EXISTS (SELECT 1 FROM bookmarks WHERE worktree_id = ?1)
           OR EXISTS (SELECT 1 FROM runs WHERE worktree_id = ?1 AND ended_ms IS NULL)",
        [id],
        |row| row.get(0),
    )?;
    if bound {
        return Ok(false);
    }
    // 运行摘要自带当时的目录，不需要留住工作树。
    tx.execute(
        "UPDATE runs SET worktree_id = NULL WHERE worktree_id = ?1",
        [id],
    )?;
    tx.execute("DELETE FROM worktrees WHERE id = ?1", [id])?;
    Ok(true)
}

/// 把 `from` 的任务、运行记录和书签改挂到 `into`，再删除空壳项目。原先绑定项目根的记录改为
/// 绑定 `worktree`。
pub(super) fn absorb_card(
    tx: &Transaction<'_>,
    from: &ProjectId,
    into: &ProjectId,
    worktree: Option<&WorktreeId>,
) -> StoreResult<()> {
    // 三张表互相以 (project_id, id) 引用，逐表更新时允许暂时不一致，提交时再检查。
    tx.pragma_update(None, "defer_foreign_keys", true)?;
    let worktree = worktree.map(WorktreeId::as_str);
    for table in ["tasks", "runs", "bookmarks"] {
        tx.execute(
            &format!(
                "UPDATE {table} SET project_id = ?2, worktree_id = coalesce(worktree_id, ?3)
                 WHERE project_id = ?1"
            ),
            params![from.as_str(), into.as_str(), worktree],
        )?;
    }
    tx.execute(
        "UPDATE projects SET
           pinned = max(pinned, (SELECT pinned FROM projects WHERE id = ?1)),
           (last_opened_ms, last_opened_seq) = (SELECT last_opened_ms, last_opened_seq
             FROM projects WHERE id IN (?1, ?2) ORDER BY last_opened_seq DESC LIMIT 1)
         WHERE id = ?2",
        [from.as_str(), into.as_str()],
    )?;
    tx.execute("DELETE FROM projects WHERE id = ?1", [from.as_str()])?;
    Ok(())
}

pub(super) fn project(tx: &Transaction<'_>, id: &ProjectId) -> StoreResult<Project> {
    tx.query_row(
        &format!("{SELECT_PROJECT} WHERE id = ?1"),
        [id.as_str()],
        project_from_row,
    )
    .optional()?
    .ok_or(StoreError::NotFound("项目"))
}

/// 这个目录现在是不是登记着项目或工作树。
pub(super) fn is_occupied(tx: &Transaction<'_>, key: &PathKey) -> StoreResult<bool> {
    Ok(tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM projects WHERE path_key = ?1)
           OR EXISTS (SELECT 1 FROM worktrees WHERE path_key = ?1)",
        [key.as_str()],
        |row| row.get(0),
    )?)
}

pub(super) fn worktrees(tx: &Transaction<'_>, project: &ProjectId) -> StoreResult<Vec<Worktree>> {
    // 与项目目录相同的主工作树排在最前。
    collect(
        tx,
        &format!(
            "{SELECT_WORKTREE} WHERE project_id = ?1
             ORDER BY path_key <> (SELECT path_key FROM projects WHERE id = ?1), path_key"
        ),
        [project.as_str()],
        worktree_from_row,
    )
}

pub(super) fn collect<T>(
    tx: &Transaction<'_>,
    sql: &str,
    params: impl rusqlite::Params,
    map: impl FnMut(&Row<'_>) -> rusqlite::Result<T>,
) -> StoreResult<Vec<T>> {
    let mut statement = tx.prepare(sql)?;
    let rows = statement.query_map(params, map)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub(super) fn require_one(changed: usize, what: &'static str) -> StoreResult<()> {
    match changed {
        0 => Err(StoreError::NotFound(what)),
        _ => Ok(()),
    }
}

/// 枚举或 JSON 列含有无法识别的内容时报告具体列。
pub(super) fn unknown_value(column: &'static str) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, column.into())
}

pub(super) fn oid(row: &Row<'_>, column: usize) -> rusqlite::Result<Option<Oid>> {
    let text: Option<String> = row.get(column)?;
    text.map(|text| Oid::parse(&text).ok_or_else(|| unknown_value("提交编号")))
        .transpose()
}

fn place_from_row(row: &Row<'_>) -> rusqlite::Result<(String, PathKey, String)> {
    let key = PathKey::from_stored(row.get(1)?);
    Ok((row.get(0)?, key, row.get(2)?))
}

fn root_from_row(row: &Row<'_>) -> rusqlite::Result<Root> {
    Ok(Root {
        id: RootId::from(row.get::<_, String>(0)?),
        key: PathKey::from_stored(row.get(1)?),
        display_path: row.get(2)?,
        scanned_ms: row.get(3)?,
    })
}

fn project_from_row(row: &Row<'_>) -> rusqlite::Result<Project> {
    let markers: String = row.get(7)?;
    let access: String = row.get(8)?;
    Ok(Project {
        id: ProjectId::from(row.get::<_, String>(0)?),
        root_id: RootId::from(row.get::<_, String>(1)?),
        key: PathKey::from_stored(row.get(2)?),
        display_path: row.get(3)?,
        name: row.get(4)?,
        pinned: row.get(5)?,
        last_opened_ms: row.get(6)?,
        markers: known_markers(&markers),
        git_access: GitAccess::parse(&access).ok_or_else(|| unknown_value("git_access"))?,
        hidden: row.get(9)?,
    })
}

/// 不认识的标记可能由别的版本写下。它们只用来说明技术栈，跳过之后不影响其他内容，重扫时会更新。
fn known_markers(stored: &str) -> Vec<Marker> {
    let found: Vec<Value> = serde_json::from_str(stored).unwrap_or_default();
    let known = found.into_iter().map(serde_json::from_value);
    known.filter_map(Result::ok).collect()
}

fn worktree_from_row(row: &Row<'_>) -> rusqlite::Result<Worktree> {
    Ok(Worktree {
        id: WorktreeId::from(row.get::<_, String>(0)?),
        project_id: ProjectId::from(row.get::<_, String>(1)?),
        key: PathKey::from_stored(row.get(2)?),
        display_path: row.get(3)?,
        branch: row.get(4)?,
        head: oid(row, 5)?,
        checked_ms: row.get(6)?,
    })
}
