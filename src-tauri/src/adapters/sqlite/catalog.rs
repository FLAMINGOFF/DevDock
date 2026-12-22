//! 扫描根、项目、仓库与工作树。

use rusqlite::{OptionalExtension, Row, Transaction, params};
use serde::Deserialize;
use ts_rs::TS;

use super::{ProjectStore, ScanWriter, StoreError, StoreResult, bookmarks, materials, tasks};
use crate::domain::catalog::{Catalog, GitAccess, Project, Root, Worktree};
use crate::domain::ids::{MaterialId, ProjectId, RepositoryId, RootId, WorktreeId};
use crate::domain::location::PathKey;
use crate::domain::marker::Marker;
use crate::domain::oid::Oid;

/// 扫描发现的项目目录。
#[derive(Debug, Clone)]
pub struct NewProject {
    pub key: PathKey,
    pub display_path: String,
    pub markers: Vec<Marker>,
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
pub struct RepositoryOutcome {
    /// 仓库最终归属的项目。若同一仓库已登记在别的项目下，会和传入的编号不同。
    pub project_id: ProjectId,
    /// 因为是同一仓库的工作树而并入的项目。
    pub merged: Vec<ProjectId>,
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

/// 移除工作区时，仍位于其他工作区内的内容改挂到那个工作区。
#[derive(Debug, Clone, Default)]
pub struct Rehome {
    pub projects: Vec<(ProjectId, RootId)>,
    pub materials: Vec<(MaterialId, RootId)>,
}

impl ProjectStore {
    /// 一次读出全部登记内容。
    pub async fn catalog(&self) -> StoreResult<Catalog> {
        self.read(|tx| {
            Ok(Catalog {
                roots: roots(tx)?,
                projects: projects(tx)?,
                worktrees: all_worktrees(tx)?,
                links: materials::all(tx)?,
                tasks: tasks::all(tx)?,
                bookmarks: bookmarks::all(tx)?,
            })
        })
        .await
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

    /// 从列表移除一个工作区及其全部记录。磁盘上的文件不受影响。
    pub async fn remove_root(&self, id: &RootId, rehome: Rehome) -> StoreResult<()> {
        let id = id.clone();
        self.write(move |tx| remove_root(tx, &id, &rehome)).await
    }

    pub async fn projects(&self) -> StoreResult<Vec<Project>> {
        self.read(projects).await
    }

    pub async fn project(&self, id: &ProjectId) -> StoreResult<Project> {
        let id = id.clone();
        self.read(move |tx| project(tx, &id)).await
    }

    /// 用户手工登记的目录。
    pub async fn register_project(&self, root: &RootId, item: NewProject) -> StoreResult<Project> {
        let root = root.clone();
        self.write(move |tx| {
            let found = upsert_project(tx, &root, &item)?.ok_or(StoreError::Conflict(
                "这个目录是某个仓库的工作树，已归入对应项目。",
            ))?;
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

    /// 记录用户主动打开项目的时间。
    pub async fn touch_project(&self, id: &ProjectId, at_ms: i64) -> StoreResult<()> {
        let id = id.clone();
        self.write(move |tx| {
            let changed = tx.execute(
                "UPDATE projects SET last_opened_ms = ?2 WHERE id = ?1",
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

    /// 目录改了大小写，或用户确认了新位置后更新位置键。
    pub async fn rekey_project(
        &self,
        id: &ProjectId,
        key: &PathKey,
        display_path: &str,
    ) -> StoreResult<()> {
        let (id, key, display_path) = (id.clone(), key.clone(), display_path.to_owned());
        self.write(move |tx| {
            let changed = tx.execute(
                "UPDATE projects SET path_key = ?2, display_path = ?3 WHERE id = ?1",
                params![id.as_str(), key.as_str(), display_path],
            )?;
            require_one(changed, "项目")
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

    pub async fn refresh_worktree(
        &self,
        id: &WorktreeId,
        branch: Option<String>,
        head: Option<Oid>,
        checked_ms: i64,
    ) -> StoreResult<()> {
        let id = id.clone();
        self.write(move |tx| {
            tx.execute(
                "UPDATE worktrees SET branch = ?2, head_oid = ?3, checked_ms = ?4
                 WHERE id = ?1 AND checked_ms <= ?4",
                params![id.as_str(), branch, head.map(String::from), checked_ms],
            )?;
            Ok(())
        })
        .await
    }
}

impl ScanWriter<'_> {
    /// 写入一批发现结果，返回每个目录对应的项目。
    ///
    /// 只刷新证据，不改动显示名、固定、隐藏和许可。已知是某个仓库工作树的目录不会另建项目，
    /// 对应位置返回空。
    pub async fn apply_projects(
        &self,
        root: &RootId,
        found: Vec<NewProject>,
    ) -> StoreResult<Vec<Option<Project>>> {
        let root = root.clone();
        self.write(move |tx| {
            found
                .iter()
                .map(|item| upsert_project(tx, &root, item))
                .collect()
        })
        .await
    }

    /// 登记仓库与工作树。公共目录相同的归为一个仓库，独立克隆的公共目录不同，因此分开。
    ///
    /// `rebind` 表示用户刚刚重新许可，允许该项目改为指向另一个仓库。
    pub async fn apply_repository(
        &self,
        project: &ProjectId,
        found: FoundRepository,
        rebind: bool,
        checked_ms: i64,
    ) -> StoreResult<RepositoryOutcome> {
        let project = project.clone();
        self.write(move |tx| apply_repository(tx, &project, &found, rebind, checked_ms))
            .await
    }

    pub async fn finish_scan(&self, root: &RootId, at_ms: i64) -> StoreResult<()> {
        let root = root.clone();
        self.write(move |tx| {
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

fn roots(tx: &Transaction<'_>) -> StoreResult<Vec<Root>> {
    collect(
        tx,
        "SELECT id, path_key, display_path, scanned_ms FROM roots ORDER BY display_path",
        [],
        root_from_row,
    )
}

/// 固定的在前，其余按用户主动打开的时间排序。扫描时间不参与排序。
fn projects(tx: &Transaction<'_>) -> StoreResult<Vec<Project>> {
    collect(
        tx,
        &format!(
            "{SELECT_PROJECT} ORDER BY pinned DESC, last_opened_ms IS NULL,
             last_opened_ms DESC, name COLLATE NOCASE, id"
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

fn remove_root(tx: &Transaction<'_>, id: &RootId, rehome: &Rehome) -> StoreResult<()> {
    for (project, root) in &rehome.projects {
        tx.execute(
            "UPDATE projects SET root_id = ?2 WHERE id = ?1",
            [project.as_str(), root.as_str()],
        )?;
    }
    for (material, root) in &rehome.materials {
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
    require_one(
        tx.execute("DELETE FROM roots WHERE id = ?1", [id])?,
        "工作区",
    )
}

fn upsert_project(
    tx: &Transaction<'_>,
    root: &RootId,
    item: &NewProject,
) -> StoreResult<Option<Project>> {
    let belongs_to_other: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM worktrees w JOIN projects p ON p.id = w.project_id
         WHERE w.path_key = ?1 AND p.path_key <> ?1)",
        [item.key.as_str()],
        |row| row.get(0),
    )?;
    if belongs_to_other {
        return Ok(None);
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
    Ok(Some(tx.query_row(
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
) -> StoreResult<RepositoryOutcome> {
    project(tx, project_id)?;
    let registered: Option<String> = tx
        .query_row(
            "SELECT common_dir_key FROM repositories WHERE project_id = ?1",
            [project_id.as_str()],
            |row| row.get(0),
        )
        .optional()?;
    let owner: Option<String> = tx
        .query_row(
            "SELECT project_id FROM repositories WHERE common_dir_key = ?1",
            [found.common_dir.as_str()],
            |row| row.get(0),
        )
        .optional()?;
    let owner = match (owner.map(ProjectId::from), registered) {
        (Some(owner), None) => owner,
        (Some(owner), Some(_)) if &owner == project_id => owner,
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

    let mut merged = Vec::new();
    if &owner != project_id {
        tx.execute(
            "UPDATE projects SET git_access = 'allowed' WHERE id = ?1",
            [owner.as_str()],
        )?;
    }
    for item in &found.worktrees {
        let id = upsert_worktree(tx, &owner, item, checked_ms)?;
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
            merged.push(other);
        }
    }
    prune_worktrees(tx, &owner, found)?;
    Ok(RepositoryOutcome {
        project_id: owner,
        merged,
    })
}

fn upsert_worktree(
    tx: &Transaction<'_>,
    project: &ProjectId,
    item: &FoundWorktree,
    checked_ms: i64,
) -> StoreResult<WorktreeId> {
    let existing: Option<(String, String)> = tx
        .query_row(
            "SELECT id, project_id FROM worktrees WHERE path_key = ?1",
            [item.key.as_str()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let head = item.head.as_ref().map(Oid::as_str);
    match existing {
        Some((_, owner)) if owner != project.as_str() => Err(StoreError::RepositoryChanged),
        Some((id, _)) => {
            // 较早开始的核对可能较晚写入，不能盖掉更新的结果。
            tx.execute(
                "UPDATE worktrees SET branch = ?2, head_oid = ?3, checked_ms = ?4
                 WHERE id = ?1 AND checked_ms <= ?4",
                params![id, item.branch, head, checked_ms],
            )?;
            Ok(id.into())
        }
        None => {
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
            Ok(id)
        }
    }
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
        if registered {
            continue;
        }
        tx.execute(
            "DELETE FROM worktrees WHERE id = ?1
             AND NOT EXISTS (SELECT 1 FROM tasks WHERE worktree_id = ?1)
             AND NOT EXISTS (SELECT 1 FROM runs WHERE worktree_id = ?1)
             AND NOT EXISTS (SELECT 1 FROM bookmarks WHERE worktree_id = ?1)",
            [item.id.as_str()],
        )?;
    }
    Ok(())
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
           last_opened_ms = nullif(max(coalesce(last_opened_ms, 0),
             (SELECT coalesce(last_opened_ms, 0) FROM projects WHERE id = ?1)), 0)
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
        markers: serde_json::from_str(&markers).map_err(|_| unknown_value("markers_json"))?,
        git_access: GitAccess::parse(&access).ok_or_else(|| unknown_value("git_access"))?,
        hidden: row.get(9)?,
    })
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
