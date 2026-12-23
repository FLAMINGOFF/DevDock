//! 任务与运行。
//!
//! 页面只能传任务编号、预览凭据和运行编号，不能传程序或命令。实际启动什么由核心根据保存的
//! 模板决定，停止时用的是启动时得到的进程树。

use devdock_core::app::{RunFrame, RunPreview, RunView, TaskBoard, TaskDraft};
use devdock_core::domain::ids::{PlanId, ProjectId, RunId, TaskId};
use devdock_core::{AppError, AppResult, ErrorCode};
use tauri::{State, WebviewWindow};

use crate::desk::{Desk, Space};
use crate::dialogs;

type Shared<'a> = State<'a, Desk>;

#[tauri::command]
pub async fn task_board(
    desk: Shared<'_>,
    space: Space,
    project_id: ProjectId,
) -> AppResult<TaskBoard> {
    desk.app(space).await?.task_board(&project_id).await
}

#[tauri::command]
pub async fn save_task(desk: Shared<'_>, space: Space, draft: TaskDraft) -> AppResult<TaskId> {
    desk.app(space).await?.save_task(draft).await
}

#[tauri::command]
pub async fn delete_task(desk: Shared<'_>, space: Space, task_id: TaskId) -> AppResult<()> {
    desk.app(space).await?.delete_task(&task_id).await
}

/// 凭据与窗口绑定，只有发起预览的窗口能用它启动。
#[tauri::command]
pub async fn prepare_run(
    window: WebviewWindow,
    desk: Shared<'_>,
    space: Space,
    task_id: TaskId,
    port: Option<u16>,
) -> AppResult<RunPreview> {
    let app = desk.app(space).await?;
    app.prepare_run(window.label(), &task_id, port).await
}

#[tauri::command]
pub async fn start_run(
    window: WebviewWindow,
    desk: Shared<'_>,
    space: Space,
    plan_id: PlanId,
) -> AppResult<RunView> {
    let app = desk.app(space).await?;
    app.start_run(window.label(), &plan_id).await
}

#[tauri::command]
pub async fn stop_run(desk: Shared<'_>, space: Space, run_id: RunId, force: bool) -> AppResult<()> {
    desk.app(space).await?.stop_run(&run_id, force).await
}

/// 等到有新内容再返回。页面处理完一批才会要下一批。
#[tauri::command]
pub async fn watch_run(
    desk: Shared<'_>,
    space: Space,
    run_id: RunId,
    after: u64,
    seen: u64,
) -> AppResult<RunFrame> {
    let app = desk.app(space).await?;
    app.watch_run(&run_id, after, seen).await
}

#[tauri::command]
pub async fn active_runs(desk: Shared<'_>, space: Space) -> AppResult<Vec<RunView>> {
    desk.app(space).await?.active_runs().await
}

/// 在默认浏览器里打开服务。地址由核心给出，只会是本机地址。
#[tauri::command]
pub async fn open_run(desk: Shared<'_>, space: Space, run_id: RunId) -> AppResult<()> {
    let url = desk.app(space).await?.run_url(&run_id)?;
    tauri_plugin_opener::open_url(url, None::<&str>)
        .map_err(|error| AppError::new(ErrorCode::Internal, format!("浏览器没有打开：{error}")))
}

/// 请用户指出工具的位置。取消时返回假。
#[tauri::command]
pub async fn pick_tool(
    window: WebviewWindow,
    desk: Shared<'_>,
    space: Space,
    name: String,
) -> AppResult<bool> {
    let app = desk.app(space).await?;
    match dialogs::pick_program(&window, &format!("选择 {name} 程序")).await? {
        Some(program) => app.set_tool(&name, &program).await.map(|()| true),
        None => Ok(false),
    }
}

#[tauri::command]
pub async fn use_found_tool(desk: Shared<'_>, space: Space, name: String) -> AppResult<()> {
    desk.app(space).await?.use_found_tool(&name).await
}
