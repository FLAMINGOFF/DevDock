//! 窗口和退出。

use devdock_core::app::RunView;
use devdock_core::{AppError, AppResult, ErrorCode};
use tauri::ipc::Channel;
use tauri::{AppHandle, State};

use crate::exit::{self, Exit};

/// 页面载入后登记一次。要退出但还有任务在运行时，会收到这些任务。
#[tauri::command]
pub fn watch_exit(exit: State<'_, Exit>, on_request: Channel<Vec<RunView>>) {
    exit.listen(on_request);
}

/// 页面已经显示了对话框，不必再用系统对话框。
#[tauri::command]
pub fn exit_shown(exit: State<'_, Exit>) {
    exit.shown();
}

/// 停止全部任务并退出。用户已经在对话框里确认。
#[tauri::command]
pub async fn quit(app: AppHandle) {
    exit::quit(&app).await;
}

/// 收起窗口，任务继续运行。
#[tauri::command]
pub async fn run_in_background(app: AppHandle) -> AppResult<()> {
    crate::hide(&app)
        .map_err(|error| AppError::new(ErrorCode::Internal, format!("窗口没有收起：{error}")))
}
