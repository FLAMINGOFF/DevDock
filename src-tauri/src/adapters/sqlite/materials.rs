//! 资料目录与提交的关联。
//!
//! 扫描器只能写入候选。确认与忽略只经由 [`ProjectStore::review`]，重扫永远不会覆盖。用户手工
//! 添加的资料带有 `manual` 标记，重扫只会给它补上解析到的提交，不会收回。

use rusqlite::{OptionalExtension, Row, Transaction, params};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::catalog::{self, collect, oid, unknown_value};
use super::{ProjectStore, ScanWriter, StoreError, StoreResult};
use crate::domain::catalog::{GitAccess, MaterialLink, Project};
use crate::domain::ids::{MaterialId, ProjectId, RootId};
use crate::domain::location::PathKey;
use crate::domain::material::LinkState;
use crate::domain::oid::Oid;
use crate::domain::scan::Subject;

/// 扫描得到的一条候选证据。
#[derive(Debug, Clone)]
pub struct FoundMaterial {
    pub root_id: RootId,
    pub key: PathKey,
    pub display_path: String,
    pub hint: String,
    pub oid: Option<Oid>,
}

/// 用户做决定时界面上显示的内容。写入前会再次比对，防止覆盖已经变化的记录。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LinkSeen {
    pub state: LinkState,
    pub oid: Option<Oid>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ReviewDecision {
    /// 确认指向某个已核实存在的提交。
    Confirm {
        oid: Oid,
    },
    Ignore,
    /// 撤销确认或恢复已忽略的建议。
    Reopen,
}

impl ProjectStore {
    pub async fn links(&self, project: &ProjectId) -> StoreResult<Vec<MaterialLink>> {
        let project = project.clone();
        self.read(move |tx| {
            collect(
                tx,
                &format!("{SELECT_LINK} WHERE l.project_id = ?1 ORDER BY m.path_key"),
                [project.as_str()],
                link_from_row,
            )
        })
        .await
    }

    pub async fn link(
        &self,
        project: &ProjectId,
        material: &MaterialId,
    ) -> StoreResult<MaterialLink> {
        let (project, material) = (project.clone(), material.clone());
        self.read(move |tx| link(tx, &project, &material)).await
    }

    /// 用户手工添加的资料。选好版本就直接确认，没有选则留作待确认。
    ///
    /// 已经在列表里的资料再次添加时，用户做过的确认和选定的版本都保留。
    pub async fn attach_material(
        &self,
        project: &ProjectId,
        item: FoundMaterial,
    ) -> StoreResult<MaterialLink> {
        let project = project.clone();
        self.write(move |tx| {
            require_vacant(tx, &item.key)?;
            insert_material(tx, &item)?;
            let state = match item.oid {
                Some(_) => LinkState::Confirmed,
                None => LinkState::Candidate,
            };
            tx.execute(
                "INSERT INTO material_links
                   (material_id, project_id, rev_hint, full_oid, state, manual)
                 SELECT id, ?2, ?3, ?4, ?5, 1 FROM materials WHERE path_key = ?1
                 ON CONFLICT(project_id, material_id) DO UPDATE SET manual = 1,
                   full_oid = coalesce(excluded.full_oid, full_oid),
                   state = CASE WHEN excluded.full_oid IS NULL AND state = 'confirmed'
                     THEN state ELSE excluded.state END",
                params![
                    item.key.as_str(),
                    project.as_str(),
                    item.hint,
                    item.oid.as_ref().map(Oid::as_str),
                    state.as_str(),
                ],
            )?;
            Ok(tx.query_row(
                &format!("{SELECT_LINK} WHERE l.project_id = ?1 AND m.path_key = ?2"),
                [project.as_str(), item.key.as_str()],
                link_from_row,
            )?)
        })
        .await
    }

    /// 记录用户的决定。只要记录和 `seen` 不一致就拒绝，要求先刷新。
    pub async fn review(
        &self,
        project: &ProjectId,
        material: &MaterialId,
        seen: LinkSeen,
        decision: ReviewDecision,
    ) -> StoreResult<MaterialLink> {
        let (project, material) = (project.clone(), material.clone());
        self.write(move |tx| {
            let current = link(tx, &project, &material)?;
            if current.state != seen.state || current.oid != seen.oid {
                return Err(StoreError::Stale);
            }
            let (state, oid) = match decision {
                ReviewDecision::Confirm { oid } => (LinkState::Confirmed, Some(oid)),
                ReviewDecision::Ignore => (LinkState::Ignored, current.oid),
                ReviewDecision::Reopen => (LinkState::Candidate, current.oid),
            };
            tx.execute(
                "UPDATE material_links SET state = ?3, full_oid = ?4
                 WHERE project_id = ?1 AND material_id = ?2",
                params![
                    project.as_str(),
                    material.as_str(),
                    state.as_str(),
                    oid.as_ref().map(Oid::as_str)
                ],
            )?;
            link(tx, &project, &material)
        })
        .await
    }
}

impl ScanWriter<'_> {
    /// 写入一个项目本轮的全部候选。`checked` 是本轮实际检查过的目录，`found` 是其中构成候选的。
    ///
    /// 检查过但不再构成候选的旧建议会被收回，见 [`withdraw`]。没检查到的目录不动。
    ///
    /// 匹配要查询 Git，期间登记的内容可能已经变了，所以这里按现在的情况再核对一遍。资料已经按更晚的
    /// 读取更新过，或者项目被移除、并入别的项目、换了位置、收回了许可时，什么也不写。
    pub async fn apply_materials(
        &self,
        project: &Project,
        checked: Vec<PathKey>,
        found: Vec<FoundMaterial>,
    ) -> StoreResult<()> {
        let (project, place) = (project.id.clone(), project.key.clone());
        self.write(move |tx, reading| {
            let subject = Subject::Materials(project.clone());
            if reading.is_outdated(std::slice::from_ref(&subject)) {
                return Ok(());
            }
            match catalog::project(tx, &project) {
                Ok(now) if now.git_access == GitAccess::Allowed && now.key == place => {}
                Ok(_) | Err(StoreError::NotFound(_)) => return Ok(()),
                Err(error) => return Err(error),
            }
            for key in checked {
                match found.iter().find(|item| item.key == key) {
                    // 刚刚登记成项目或工作树的目录不再是资料。
                    Some(item) if !catalog::is_occupied(tx, &key)? => {
                        upsert_candidate(tx, &project, item)?;
                    }
                    _ => withdraw(tx, &key, Some(&project))?,
                }
            }
            reading.record([subject]);
            Ok(())
        })
        .await
    }
}

/// 收回一个目录上的自动建议。没有指定项目时，对所有项目生效。
///
/// 只动用户没有碰过的：已确认和已忽略的关联、手工添加的资料，以及被书签引用的记录都保留。
pub(super) fn withdraw(
    tx: &Transaction<'_>,
    key: &PathKey,
    project: Option<&ProjectId>,
) -> StoreResult<()> {
    tx.execute(
        "DELETE FROM material_links WHERE state = 'candidate' AND manual = 0
         AND material_id = (SELECT id FROM materials WHERE path_key = ?1)
         AND (?2 IS NULL OR project_id = ?2)
         AND NOT EXISTS (SELECT 1 FROM bookmarks b
           WHERE b.project_id = material_links.project_id
           AND b.material_id = material_links.material_id)",
        params![key.as_str(), project.map(ProjectId::as_str)],
    )?;
    Ok(())
}

pub(super) fn all(tx: &Transaction<'_>) -> StoreResult<Vec<MaterialLink>> {
    collect(
        tx,
        &format!("{SELECT_LINK} ORDER BY m.path_key"),
        [],
        link_from_row,
    )
}

const SELECT_LINK: &str = "SELECT l.material_id, l.project_id, m.root_id, m.path_key,
    m.display_path, l.rev_hint, l.full_oid, l.state, l.manual
    FROM material_links l JOIN materials m ON m.id = l.material_id";

/// 用户指定的资料目录不能另有身份。
pub(super) fn require_vacant(tx: &Transaction<'_>, key: &PathKey) -> StoreResult<()> {
    let is_root: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM roots WHERE path_key = ?1)",
        [key.as_str()],
        |row| row.get(0),
    )?;
    if is_root || catalog::is_occupied(tx, key)? {
        return Err(StoreError::Conflict(
            "这个目录已经是工作区、项目或工作树，不能再作为资料。",
        ));
    }
    Ok(())
}

fn insert_material(tx: &Transaction<'_>, item: &FoundMaterial) -> StoreResult<()> {
    tx.execute(
        "INSERT INTO materials (id, root_id, path_key, display_path) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(path_key) DO NOTHING",
        params![
            MaterialId::new().as_str(),
            item.root_id.as_str(),
            item.key.as_str(),
            item.display_path
        ],
    )?;
    Ok(())
}

/// 手工添加、还没有确认的资料也会补上解析结果。解析不到时保留它原来的版本。
///
/// 目录所在的工作区已经移除时不写。仍有别的工作区包含它的话，由下一次扫描或刷新找到。
fn upsert_candidate(
    tx: &Transaction<'_>,
    project: &ProjectId,
    item: &FoundMaterial,
) -> StoreResult<()> {
    let in_scope: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM roots WHERE id = ?1)",
        [item.root_id.as_str()],
        |row| row.get(0),
    )?;
    if !in_scope {
        return Ok(());
    }
    insert_material(tx, item)?;
    tx.execute(
        "INSERT INTO material_links (material_id, project_id, rev_hint, full_oid)
         SELECT id, ?2, ?3, ?4 FROM materials WHERE path_key = ?1
         ON CONFLICT(project_id, material_id) DO UPDATE SET rev_hint = excluded.rev_hint,
           full_oid = CASE WHEN manual = 1 THEN coalesce(excluded.full_oid, full_oid)
             ELSE excluded.full_oid END
           WHERE state = 'candidate'",
        params![
            item.key.as_str(),
            project.as_str(),
            item.hint,
            item.oid.as_ref().map(Oid::as_str)
        ],
    )?;
    Ok(())
}

fn link(
    tx: &Transaction<'_>,
    project: &ProjectId,
    material: &MaterialId,
) -> StoreResult<MaterialLink> {
    tx.query_row(
        &format!("{SELECT_LINK} WHERE l.project_id = ?1 AND l.material_id = ?2"),
        [project.as_str(), material.as_str()],
        link_from_row,
    )
    .optional()?
    .ok_or(StoreError::NotFound("资料"))
}

fn link_from_row(row: &Row<'_>) -> rusqlite::Result<MaterialLink> {
    let state: String = row.get(7)?;
    Ok(MaterialLink {
        material_id: MaterialId::from(row.get::<_, String>(0)?),
        project_id: ProjectId::from(row.get::<_, String>(1)?),
        root_id: RootId::from(row.get::<_, String>(2)?),
        key: PathKey::from_stored(row.get(3)?),
        display_path: row.get(4)?,
        hint: row.get(5)?,
        oid: oid(row, 6)?,
        state: LinkState::parse(&state).ok_or_else(|| unknown_value("state"))?,
        manual: row.get(8)?,
    })
}
