//! 续做书签。

use rusqlite::ffi::SQLITE_CONSTRAINT_FOREIGNKEY;
use rusqlite::{OptionalExtension, Row, Transaction, params};

use super::catalog::{collect, oid, require_one};
use super::{ProjectStore, StoreError, StoreResult};
use crate::domain::catalog::{Bookmark, BookmarkedMaterial, BookmarkedTask};
use crate::domain::ids::{BookmarkId, MaterialId, ProjectId, TaskId, WorktreeId};
use crate::domain::oid::Oid;

impl ProjectStore {
    /// 新建书签，或者换掉 `before` 这一版。
    ///
    /// 内容是照着 `before` 准备的。它在那之后改过就拒绝，免得迟到的保存盖掉更新的内容。已经删除的
    /// 也不会重新出现。
    pub async fn save_bookmark(&self, item: Bookmark, before: Option<Bookmark>) -> StoreResult<()> {
        self.write(move |tx| {
            if let Some(before) = &before
                && bookmark(tx, &before.id)? != *before
            {
                return Err(StoreError::Stale);
            }
            let material = item.material.as_ref();
            tx.execute(
                "INSERT INTO bookmarks (id, project_id, worktree_id, cwd_display_path,
                   material_id, material_display_path, material_oid, material_relpath,
                   head_oid, note, saved_ms, task_id, task_revision, saved_seq)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13,
                   (SELECT coalesce(max(saved_seq), 0) + 1 FROM bookmarks))
                 ON CONFLICT(id) DO UPDATE SET project_id = excluded.project_id,
                   worktree_id = excluded.worktree_id,
                   cwd_display_path = excluded.cwd_display_path,
                   material_id = excluded.material_id,
                   material_display_path = excluded.material_display_path,
                   material_oid = excluded.material_oid,
                   material_relpath = excluded.material_relpath,
                   head_oid = excluded.head_oid, note = excluded.note,
                   saved_ms = excluded.saved_ms, task_id = excluded.task_id,
                   task_revision = excluded.task_revision, saved_seq = excluded.saved_seq",
                params![
                    item.id.as_str(),
                    item.project_id.as_str(),
                    item.worktree_id.as_ref().map(WorktreeId::as_str),
                    item.cwd_display_path,
                    material.map(|material| material.id.as_str()),
                    material.map(|material| &material.display_path),
                    material.and_then(|material| material.oid.as_ref().map(Oid::as_str)),
                    material.and_then(|material| material.relpath.as_ref()),
                    item.head.as_ref().map(Oid::as_str),
                    item.note,
                    item.saved_ms,
                    item.task.as_ref().map(|task| task.id.as_str()),
                    item.task.as_ref().map(|task| task.revision),
                ],
            )
            .map_err(gone)?;
            Ok(())
        })
        .await
    }

    pub async fn bookmark(&self, id: &BookmarkId) -> StoreResult<Bookmark> {
        let id = id.clone();
        self.read(move |tx| bookmark(tx, &id)).await
    }

    pub async fn delete_bookmark(&self, id: &BookmarkId) -> StoreResult<()> {
        let id = id.clone();
        self.write(move |tx| {
            let deleted = tx.execute("DELETE FROM bookmarks WHERE id = ?1", [id.as_str()])?;
            require_one(deleted, "书签")
        })
        .await
    }
}

/// 准备内容的途中，书签引用的项目、工作树、资料或任务可能已经移除。
fn gone(error: rusqlite::Error) -> StoreError {
    let cause = error.sqlite_error().map(|cause| cause.extended_code.get());
    match cause {
        Some(SQLITE_CONSTRAINT_FOREIGNKEY) => StoreError::Stale,
        _ => error.into(),
    }
}

fn bookmark(tx: &Transaction<'_>, id: &BookmarkId) -> StoreResult<Bookmark> {
    tx.query_row(
        &format!("{SELECT_BOOKMARK} WHERE id = ?1"),
        [id.as_str()],
        bookmark_from_row,
    )
    .optional()?
    .ok_or(StoreError::NotFound("书签"))
}

const SELECT_BOOKMARK: &str = "SELECT id, project_id, worktree_id, cwd_display_path,
    material_id, material_display_path, material_oid, material_relpath, head_oid, note, saved_ms,
    task_id, task_revision FROM bookmarks";

/// 最后保存的在前。先后以保存时的序号为准，系统时间可能被调回，`saved_ms` 只用来显示。
pub(super) fn all(tx: &Transaction<'_>) -> StoreResult<Vec<Bookmark>> {
    collect(
        tx,
        &format!("{SELECT_BOOKMARK} ORDER BY saved_seq DESC"),
        [],
        bookmark_from_row,
    )
}

fn bookmark_from_row(row: &Row<'_>) -> rusqlite::Result<Bookmark> {
    let material: Option<String> = row.get(4)?;
    let task: Option<String> = row.get(11)?;
    Ok(Bookmark {
        id: BookmarkId::from(row.get::<_, String>(0)?),
        project_id: ProjectId::from(row.get::<_, String>(1)?),
        worktree_id: row.get::<_, Option<String>>(2)?.map(WorktreeId::from),
        cwd_display_path: row.get(3)?,
        material: match material {
            Some(id) => Some(BookmarkedMaterial {
                id: MaterialId::from(id),
                display_path: row.get(5)?,
                oid: oid(row, 6)?,
                relpath: row.get(7)?,
            }),
            None => None,
        },
        task: match task {
            Some(id) => Some(BookmarkedTask {
                id: TaskId::from(id),
                revision: row.get(12)?,
            }),
            None => None,
        },
        head: oid(row, 8)?,
        note: row.get(9)?,
        saved_ms: row.get(10)?,
    })
}
