//! 关联资料。

use devdock_core::AppResult;
use devdock_core::adapters::fs::listing::TextPreview;
use devdock_core::adapters::sqlite::{LinkSeen, ReviewDecision};
use devdock_core::app::{MaterialDetail, OpenTarget};
use devdock_core::domain::ids::{MaterialId, ProjectId, RootId};
use devdock_core::domain::oid::Oid;
use tauri::State;

use crate::desk::{Desk, Space};

type Shared<'a> = State<'a, Desk>;

#[tauri::command]
pub async fn get_material(
    desk: Shared<'_>,
    space: Space,
    project_id: ProjectId,
    material_id: MaterialId,
) -> AppResult<MaterialDetail> {
    let app = desk.app(space).await?;
    app.material_detail(&project_id, &material_id).await
}

/// `seen` 是界面上显示的状态。记录已经变化时拒绝写入，要求刷新。
#[tauri::command]
pub async fn review_material(
    desk: Shared<'_>,
    space: Space,
    project_id: ProjectId,
    material_id: MaterialId,
    seen: LinkSeen,
    decision: ReviewDecision,
) -> AppResult<()> {
    let app = desk.app(space).await?;
    app.review_material(&project_id, &material_id, seen, decision)
        .await?;
    Ok(())
}

#[tauri::command]
pub async fn attach_material(
    desk: Shared<'_>,
    space: Space,
    project_id: ProjectId,
    root_id: RootId,
    rel: String,
    oid: Option<Oid>,
) -> AppResult<MaterialId> {
    let app = desk.app(space).await?;
    app.attach_material(&project_id, &root_id, &rel, oid).await
}

#[tauri::command]
pub async fn relocate_material(
    desk: Shared<'_>,
    space: Space,
    project_id: ProjectId,
    material_id: MaterialId,
    root_id: RootId,
    rel: String,
) -> AppResult<()> {
    let app = desk.app(space).await?;
    app.relocate_material(&project_id, &material_id, &root_id, &rel)
        .await
}

#[tauri::command]
pub async fn preview_file(
    desk: Shared<'_>,
    space: Space,
    target: OpenTarget,
) -> AppResult<TextPreview> {
    desk.app(space).await?.preview_file(&target).await
}
