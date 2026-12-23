//! 目录移动后，把原有记录改绑到用户确认过的新位置。编号不变，书签和历史因此保留。

use rusqlite::{OptionalExtension, Transaction, params};

use super::catalog::{absorb_card, catalog, project, require_one, worktrees};
use super::{ProjectStore, StoreError, StoreResult, materials};
use crate::domain::catalog::Catalog;
use crate::domain::ids::{MaterialId, ProjectId, RootId, WorktreeId};
use crate::domain::location::PathKey;

/// 核对过的改绑。写入时现状和核对时不同就拒绝。
#[derive(Debug, Clone, Hash)]
pub struct Relocation {
    /// 核对时登记的位置。
    pub from: PathKey,
    pub root_id: RootId,
    pub key: PathKey,
    pub display_path: String,
    /// 新位置的公共 Git 目录。普通目录没有。
    pub common_dir: Option<PathKey>,
    /// 随项目一起移动的资料目录。
    pub materials: Vec<MovedMaterial>,
    /// 登记在新位置、会并进来的另一个项目。
    pub merges: Option<ProjectId>,
}

impl Relocation {
    /// 改绑 `project` 之后要合成一条、用户的决定却互相矛盾的资料。有这样的资料就不能改绑，否则会
    /// 悄悄丢掉其中一个决定。
    pub fn contradictions(&self, project: &ProjectId, catalog: &Catalog) -> Option<String> {
        catalog.contradictions(|link| {
            let merged = self.merges.as_ref() == Some(&link.project_id);
            let mut moved = self.materials.iter();
            let moved = moved.find(|moved| moved.id == link.material_id);
            (
                if merged { project } else { &link.project_id },
                moved.map_or(&link.key, |moved| &moved.key),
            )
        })
    }
}

/// 一份资料的新位置。
#[derive(Debug, Clone, Hash)]
pub struct MovedMaterial {
    pub id: MaterialId,
    pub root_id: RootId,
    pub key: PathKey,
    pub display_path: String,
}

impl ProjectStore {
    pub async fn relocate_project(&self, id: &ProjectId, to: Relocation) -> StoreResult<()> {
        let id = id.clone();
        self.write(move |tx| {
            // 相关的表互相引用，逐表更新时允许暂时不一致，提交时再检查。
            tx.pragma_update(None, "defer_foreign_keys", true)?;
            // 核对的时候还没有矛盾，是用户后来又做了决定。
            if to.contradictions(&id, &catalog(tx)?).is_some() {
                return Err(StoreError::Stale);
            }
            relocate_project(tx, &id, &to)?;
            for moved in &to.materials {
                relocate_material(tx, moved)?;
                // 项目改了名，资料的名称就不再符合它。用户确认过要一起带走，所以算作手工添加的。
                if to.from.name() != to.key.name() {
                    keep_as_manual(tx, &id, &moved.id)?;
                }
            }
            Ok(())
        })
        .await
    }

    /// 用户给 `project` 的一份资料指定了新位置。它从此算作手工添加的，重扫不会因为名称不合规则而收回。
    ///
    /// 新位置已经是另一份资料时，两份并成一份。两份各有决定、结果又不同，就拒绝，不替用户取舍。新位置
    /// 已经是工作区、项目或工作树时也拒绝，和手工添加时一样。
    pub async fn relocate_material(
        &self,
        project: &ProjectId,
        to: MovedMaterial,
    ) -> StoreResult<()> {
        let project = project.clone();
        self.write(move |tx| {
            tx.pragma_update(None, "defer_foreign_keys", true)?;
            materials::require_vacant(tx, &to.key)?;
            let catalog = catalog(tx)?;
            let contradictions = catalog.contradictions(|link| {
                let moved = link.material_id == to.id;
                (&link.project_id, if moved { &to.key } else { &link.key })
            });
            if contradictions.is_some() {
                return Err(StoreError::Conflict(
                    "新位置已经是另一份资料。两份都处理过，而且结果不同。\
                     请先对其中一份撤销确认或恢复建议，再改到这里。",
                ));
            }
            relocate_material(tx, &to)?;
            keep_as_manual(tx, &project, &to.id)
        })
        .await
    }
}

fn relocate_project(tx: &Transaction<'_>, id: &ProjectId, to: &Relocation) -> StoreResult<()> {
    let current = project(tx, id)?;
    if current.key != to.from {
        return Err(StoreError::Stale);
    }
    let main = worktrees(tx, id)?
        .into_iter()
        .find(|tree| tree.key == current.key)
        .map(|tree| tree.id);
    let owner: Option<String> = tx
        .query_row(
            "SELECT w.project_id FROM worktrees w JOIN projects p ON p.id = w.project_id
             WHERE w.path_key = ?1 AND p.path_key <> ?1",
            [to.key.as_str()],
            |row| row.get(0),
        )
        .optional()?;
    if owner.is_some() {
        return Err(StoreError::Conflict("新位置已经是另一个工作树。"));
    }
    // 扫描可能已经为新位置建了一条记录，先把它并进来，再改绑。
    let other: Option<String> = tx
        .query_row(
            "SELECT id FROM projects WHERE path_key = ?1 AND id <> ?2",
            [to.key.as_str(), id.as_str()],
            |row| row.get(0),
        )
        .optional()?;
    let other = other.map(ProjectId::from);
    if other != to.merges {
        return Err(StoreError::Stale);
    }
    if let Some(other) = other {
        let kept = main.as_ref().map(|main| (main, &to.key));
        absorb_repository(tx, &other, id, kept)?;
        absorb_card(tx, &other, id, main.as_ref())?;
    }
    tx.execute(
        "UPDATE projects SET root_id = ?2, path_key = ?3, display_path = ?4 WHERE id = ?1",
        params![
            id.as_str(),
            to.root_id.as_str(),
            to.key.as_str(),
            to.display_path
        ],
    )?;
    if let Some(common_dir) = &to.common_dir {
        tx.execute(
            "UPDATE repositories SET common_dir_key = ?2 WHERE project_id = ?1",
            [id.as_str(), common_dir.as_str()],
        )?;
    }
    if let Some(main) = main {
        tx.execute(
            "UPDATE worktrees SET path_key = ?2, display_path = ?3 WHERE id = ?1",
            params![main.as_str(), to.key.as_str(), to.display_path],
        )?;
    }
    // 这里现在是项目，之前给别的项目提过的资料建议不再成立。
    materials::withdraw(tx, &to.key, None)
}

/// 把 `other` 的工作树和资料关联并入 `into`。仓库登记以 `into` 的为准，它没有时沿用 `other` 的。
///
/// `kept` 是 `into` 的主工作树和它的新位置。`other` 在同一位置的工作树并到它上面，其余的保留
/// 原来的编号。
pub(super) fn absorb_repository(
    tx: &Transaction<'_>,
    other: &ProjectId,
    into: &ProjectId,
    kept: Option<(&WorktreeId, &PathKey)>,
) -> StoreResult<()> {
    tx.pragma_update(None, "defer_foreign_keys", true)?;
    let (from, to) = (other.as_str(), into.as_str());
    let has_repository: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM repositories WHERE project_id = ?1)",
        [to],
        |row| row.get(0),
    )?;
    for tree in worktrees(tx, other)? {
        match kept {
            Some((main, key)) if &tree.key == key => {
                for table in ["tasks", "runs", "bookmarks"] {
                    tx.execute(
                        &format!("UPDATE {table} SET worktree_id = ?2 WHERE worktree_id = ?1"),
                        [tree.id.as_str(), main.as_str()],
                    )?;
                }
                tx.execute("DELETE FROM worktrees WHERE id = ?1", [tree.id.as_str()])?;
            }
            _ => {
                tx.execute(
                    "UPDATE worktrees SET project_id = ?2 WHERE id = ?1",
                    [tree.id.as_str(), to],
                )?;
            }
        }
    }
    if has_repository {
        tx.execute("DELETE FROM repositories WHERE project_id = ?1", [from])?;
    } else {
        tx.execute(
            "UPDATE repositories SET project_id = ?2 WHERE project_id = ?1",
            [from, to],
        )?;
        tx.execute(
            "UPDATE projects SET git_access = (SELECT git_access FROM projects WHERE id = ?1)
             WHERE id = ?2",
            [from, to],
        )?;
    }
    // 同一份资料在两边都有关联时，以用户做过决定的为准。删掉另一条之前，先把它的信息补过来。
    for (own, other) in [(from, to), (to, from)] {
        tx.execute(
            "UPDATE material_links AS own SET manual = max(own.manual, other.manual),
               full_oid = coalesce(own.full_oid, other.full_oid)
             FROM material_links AS other
             WHERE own.project_id = ?1 AND other.project_id = ?2
               AND own.material_id = other.material_id",
            [own, other],
        )?;
    }
    tx.execute(
        "DELETE FROM material_links WHERE project_id = ?1 AND material_id IN
           (SELECT material_id FROM material_links WHERE project_id = ?2 AND state <> 'candidate')",
        [from, to],
    )?;
    tx.execute(
        "DELETE FROM material_links WHERE project_id = ?2 AND material_id IN
           (SELECT material_id FROM material_links WHERE project_id = ?1)",
        [from, to],
    )?;
    tx.execute(
        "UPDATE material_links SET project_id = ?2 WHERE project_id = ?1",
        [from, to],
    )?;
    Ok(())
}

fn keep_as_manual(
    tx: &Transaction<'_>,
    project: &ProjectId,
    material: &MaterialId,
) -> StoreResult<()> {
    tx.execute(
        "UPDATE material_links SET manual = 1 WHERE project_id = ?1 AND material_id = ?2",
        [project.as_str(), material.as_str()],
    )?;
    Ok(())
}

fn relocate_material(tx: &Transaction<'_>, to: &MovedMaterial) -> StoreResult<()> {
    let id = to.id.as_str();
    let other: Option<String> = tx
        .query_row(
            "SELECT id FROM materials WHERE path_key = ?1 AND id <> ?2",
            [to.key.as_str(), id],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(other) = other {
        let ids = [other.as_str(), id];
        for statement in [
            // 两边都和同一个项目有关联时只留一条，先把另一条的信息补过来。
            "UPDATE material_links AS own SET manual = max(own.manual, other.manual),
               full_oid = coalesce(own.full_oid, other.full_oid)
             FROM material_links AS other
             WHERE own.material_id IN (?1, ?2) AND other.material_id IN (?1, ?2)
               AND own.material_id <> other.material_id AND own.project_id = other.project_id",
            "DELETE FROM material_links WHERE material_id = ?1 AND state = 'candidate'
               AND project_id IN (SELECT project_id FROM material_links WHERE material_id = ?2)",
            "DELETE FROM material_links WHERE material_id = ?2
               AND project_id IN (SELECT project_id FROM material_links WHERE material_id = ?1)",
            "UPDATE material_links SET material_id = ?2 WHERE material_id = ?1",
            "UPDATE bookmarks SET material_id = ?2 WHERE material_id = ?1",
        ] {
            tx.execute(statement, ids)?;
        }
        tx.execute("DELETE FROM materials WHERE id = ?1", [other.as_str()])?;
    }
    let changed = tx.execute(
        "UPDATE materials SET root_id = ?2, path_key = ?3, display_path = ?4 WHERE id = ?1",
        params![id, to.root_id.as_str(), to.key.as_str(), to.display_path],
    )?;
    require_one(changed, "资料")
}
