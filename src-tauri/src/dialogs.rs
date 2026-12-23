//! 系统对话框。路径只在 Rust 端流转，页面拿不到选择目录以外的能力。

use std::path::PathBuf;

use devdock_core::{AppError, AppResult};
use tauri::WebviewWindow;
use tauri_plugin_dialog::{
    DialogExt, FileDialogBuilder, FilePath, MessageDialogButtons, MessageDialogKind,
};
use tokio::sync::oneshot;

/// 请用户选一个目录。取消时返回空。
pub async fn pick_folder(window: &WebviewWindow, title: &str) -> AppResult<Option<PathBuf>> {
    let (reply, picked) = oneshot::channel();
    dialog(window, title).pick_folder(move |folder| {
        let _ = reply.send(folder);
    });
    answer(picked).await
}

/// 请用户选一个可执行程序。
pub async fn pick_program(window: &WebviewWindow, title: &str) -> AppResult<Option<PathBuf>> {
    let (reply, picked) = oneshot::channel();
    let mut dialog = dialog(window, title);
    if cfg!(windows) {
        dialog = dialog.add_filter("程序", &["exe"]);
    }
    dialog.pick_file(move |file| {
        let _ = reply.send(file);
    });
    answer(picked).await
}

/// 请用户确认一件事。只在页面不能显示自己的对话框时使用。
pub async fn confirm(window: &WebviewWindow, message: &str, action: &str) -> bool {
    let (reply, answer) = oneshot::channel();
    window
        .dialog()
        .message(message)
        .title("DevDock")
        .parent(window)
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::OkCancelCustom(
            action.to_owned(),
            "取消".to_owned(),
        ))
        .show(move |confirmed| {
            let _ = reply.send(confirmed);
        });
    answer.await.unwrap_or(false)
}

fn dialog(window: &WebviewWindow, title: &str) -> FileDialogBuilder<tauri::Wry> {
    window.dialog().file().set_parent(window).set_title(title)
}

async fn answer(picked: oneshot::Receiver<Option<FilePath>>) -> AppResult<Option<PathBuf>> {
    // 窗口关闭时对话框随之消失，按取消处理。
    let Ok(Some(picked)) = picked.await else {
        return Ok(None);
    };
    picked
        .into_path()
        .map(Some)
        .map_err(|_| AppError::invalid("请选择本机目录或程序。"))
}
