//! 续做书签。恢复只返回核对结果，后续每一步都由用户另行确认。

use devdock_core::AppResult;
use devdock_core::app::{BookmarkDraft, BookmarkView, ResumePlan};
use devdock_core::domain::fingerprint::Fingerprint;
use devdock_core::domain::ids::BookmarkId;
use tauri::State;

use crate::desk::{Desk, Space};

type Shared<'a> = State<'a, Desk>;

/// 更新已有的书签时，`seen` 是界面上显示的那一版的指纹。
#[tauri::command]
pub async fn save_bookmark(
    desk: Shared<'_>,
    space: Space,
    draft: BookmarkDraft,
    seen: Option<Fingerprint>,
) -> AppResult<BookmarkView> {
    let app = desk.app(space).await?;
    match seen {
        Some(seen) => app.update_bookmark(draft, seen).await,
        None => app.save_bookmark(draft).await,
    }
}

#[tauri::command]
pub async fn delete_bookmark(
    desk: Shared<'_>,
    space: Space,
    bookmark_id: BookmarkId,
) -> AppResult<()> {
    desk.app(space).await?.delete_bookmark(&bookmark_id).await
}

#[tauri::command]
pub async fn preview_resume(
    desk: Shared<'_>,
    space: Space,
    bookmark_id: BookmarkId,
) -> AppResult<ResumePlan> {
    desk.app(space).await?.preview_resume(&bookmark_id).await
}
