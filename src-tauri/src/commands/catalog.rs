//! 工作区、项目和扫描。

use std::sync::Arc;

use devdock_core::AppResult;
use devdock_core::adapters::sqlite::ProjectEdit;
use devdock_core::app::{
    AccessOutcome, Overview, Place, ProjectView, RelocationPreview, RemovalPreview, ScanEvent,
    ScanReport, SearchResults, Update,
};
use devdock_core::domain::fingerprint::Fingerprint;
use devdock_core::domain::ids::{ProjectId, RootId, WorktreeId};
use tauri::ipc::Channel;
use tauri::{State, WebviewWindow};

use crate::desk::{Desk, Space};
use crate::dialogs;

type Shared<'a> = State<'a, Desk>;

/// 持续接收变化通知。订阅之前的变化不会补发，所以订阅之后要再取一次快照。
#[tauri::command]
pub async fn subscribe(
    desk: Shared<'_>,
    space: Space,
    on_update: Channel<Update>,
) -> AppResult<()> {
    let mut updates = desk.app(space).await?.subscribe();
    let feed = tokio::spawn(async move {
        while let Some(update) = updates.next().await {
            if on_update.send(update).is_err() {
                break;
            }
        }
    });
    desk.follow(space, feed).await;
    Ok(())
}

#[tauri::command]
pub async fn overview(desk: Shared<'_>, space: Space) -> AppResult<Overview> {
    desk.app(space).await?.overview().await
}

#[tauri::command]
pub async fn search(desk: Shared<'_>, space: Space, text: String) -> AppResult<SearchResults> {
    desk.app(space).await?.search(&text).await
}

/// 请用户选择工作区。取消时返回空。
#[tauri::command]
pub async fn pick_root(
    window: WebviewWindow,
    desk: Shared<'_>,
    space: Space,
) -> AppResult<Option<RootId>> {
    let app = desk.app(space).await?;
    match dialogs::pick_folder(&window, "选择要管理的工作区").await? {
        Some(dir) => Ok(Some(app.add_root(&dir).await?.id)),
        None => Ok(None),
    }
}

/// 请用户选择工作区内的一个目录。
#[tauri::command]
pub async fn pick_place(
    window: WebviewWindow,
    desk: Shared<'_>,
    space: Space,
    title: String,
) -> AppResult<Option<Place>> {
    let app = desk.app(space).await?;
    match dialogs::pick_folder(&window, &title).await? {
        Some(dir) => Ok(Some(app.place(&dir).await?)),
        None => Ok(None),
    }
}

#[tauri::command]
pub async fn scan_root(
    desk: Shared<'_>,
    space: Space,
    root_id: RootId,
    on_event: Channel<ScanEvent>,
) -> AppResult<ScanReport> {
    let sink = Arc::new(move |event| {
        let _ = on_event.send(event);
    });
    desk.app(space).await?.scan_root(&root_id, sink).await
}

#[tauri::command]
pub async fn cancel_scan(desk: Shared<'_>, space: Space, root_id: RootId) -> AppResult<()> {
    desk.app(space).await?.cancel_scan(&root_id);
    Ok(())
}

#[tauri::command]
pub async fn scan_report(
    desk: Shared<'_>,
    space: Space,
    root_id: RootId,
) -> AppResult<Option<ScanReport>> {
    desk.app(space).await?.scan_report(&root_id).await
}

/// 移除之前的预览。
#[tauri::command]
pub async fn root_usage(
    desk: Shared<'_>,
    space: Space,
    root_id: RootId,
) -> AppResult<RemovalPreview> {
    desk.app(space).await?.preview_removal(&root_id).await
}

/// `seen` 是用户确认的那份预览的指纹。
#[tauri::command]
pub async fn remove_root(
    desk: Shared<'_>,
    space: Space,
    root_id: RootId,
    seen: Fingerprint,
) -> AppResult<()> {
    let app = desk.app(space).await?;
    app.confirm_removal(&root_id, seen).await
}

#[tauri::command]
pub async fn register_folder(
    desk: Shared<'_>,
    space: Space,
    root_id: RootId,
    rel: String,
) -> AppResult<ProjectId> {
    let app = desk.app(space).await?;
    Ok(app.register_folder(&root_id, &rel).await?.id)
}

#[tauri::command]
pub async fn edit_project(
    desk: Shared<'_>,
    space: Space,
    project_id: ProjectId,
    edit: ProjectEdit,
) -> AppResult<()> {
    desk.app(space).await?.edit_project(&project_id, edit).await
}

#[tauri::command]
pub async fn open_project(desk: Shared<'_>, space: Space, project_id: ProjectId) -> AppResult<()> {
    desk.app(space).await?.open_project(&project_id).await
}

#[tauri::command]
pub async fn set_git_access(
    desk: Shared<'_>,
    space: Space,
    project_id: ProjectId,
    allowed: bool,
) -> AppResult<AccessOutcome> {
    let app = desk.app(space).await?;
    app.set_git_access(&project_id, allowed).await
}

#[tauri::command]
pub async fn get_project(
    desk: Shared<'_>,
    space: Space,
    project_id: ProjectId,
) -> AppResult<ProjectView> {
    desk.app(space).await?.project_view(&project_id).await
}

/// 重新核对仓库、工作树和资料候选。
#[tauri::command]
pub async fn refresh_project(
    desk: Shared<'_>,
    space: Space,
    project_id: ProjectId,
) -> AppResult<ProjectId> {
    desk.app(space).await?.refresh_project(&project_id).await
}

#[tauri::command]
pub async fn watch_project(
    desk: Shared<'_>,
    space: Space,
    project_id: ProjectId,
    worktree_id: Option<WorktreeId>,
) -> AppResult<()> {
    let app = desk.app(space).await?;
    app.watch_project(&project_id, worktree_id.as_ref()).await
}

#[tauri::command]
pub async fn unwatch_project(desk: Shared<'_>, space: Space) -> AppResult<()> {
    desk.app(space).await?.unwatch_project();
    Ok(())
}

#[tauri::command]
pub async fn preview_relocation(
    desk: Shared<'_>,
    space: Space,
    project_id: ProjectId,
    root_id: RootId,
    rel: String,
) -> AppResult<RelocationPreview> {
    let app = desk.app(space).await?;
    app.preview_relocation(&project_id, &root_id, &rel).await
}

/// `seen` 是用户确认的那份预览的指纹。
#[tauri::command]
pub async fn relocate_project(
    desk: Shared<'_>,
    space: Space,
    project_id: ProjectId,
    root_id: RootId,
    rel: String,
    seen: Fingerprint,
) -> AppResult<()> {
    let app = desk.app(space).await?;
    app.confirm_relocation(&project_id, &root_id, &rel, seen)
        .await
}
