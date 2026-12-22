//! 工作树状态与版本比较。

use devdock_core::AppResult;
use devdock_core::adapters::git::CommitInfo;
use devdock_core::app::{Comparison, LocalChanges, Revision, RevisionMatches};
use devdock_core::domain::ids::{ProjectId, WorktreeId};
use tauri::State;

use crate::desk::{Desk, Space};

type Shared<'a> = State<'a, Desk>;

#[tauri::command]
pub async fn worktree_status(
    desk: Shared<'_>,
    space: Space,
    project_id: ProjectId,
    worktree_id: WorktreeId,
) -> AppResult<LocalChanges> {
    let app = desk.app(space).await?;
    app.worktree_status(&project_id, &worktree_id).await
}

#[tauri::command]
pub async fn local_changes(
    desk: Shared<'_>,
    space: Space,
    project_id: ProjectId,
    worktree_id: WorktreeId,
) -> AppResult<LocalChanges> {
    let app = desk.app(space).await?;
    app.local_changes(&project_id, &worktree_id).await
}

#[tauri::command]
pub async fn history(
    desk: Shared<'_>,
    space: Space,
    project_id: ProjectId,
    worktree_id: Option<WorktreeId>,
    limit: usize,
) -> AppResult<Vec<CommitInfo>> {
    let app = desk.app(space).await?;
    app.history(&project_id, worktree_id.as_ref(), limit).await
}

#[tauri::command]
pub async fn resolve_revision(
    desk: Shared<'_>,
    space: Space,
    project_id: ProjectId,
    text: String,
) -> AppResult<RevisionMatches> {
    let app = desk.app(space).await?;
    app.resolve_revision(&project_id, &text).await
}

#[tauri::command]
pub async fn compare_revisions(
    desk: Shared<'_>,
    space: Space,
    project_id: ProjectId,
    from: Revision,
    to: Revision,
    offset: usize,
) -> AppResult<Comparison> {
    let app = desk.app(space).await?;
    app.compare_revisions(&project_id, &from, &to, offset).await
}
