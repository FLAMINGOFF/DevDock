//! 退出。
//!
//! 有任务在运行时，先由页面列出它们，请用户选择停止并退出、留在后台或取消。页面没有反应时
//! 改用系统对话框，所以任何时候都能退出。

use std::sync::Mutex;
use std::time::Duration;

use devdock_core::app::RunView;
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager};
use tokio::sync::oneshot;

use crate::desk::Desk;
use crate::{WINDOW, dialogs, wake};

/// 页面应当在这段时间内显示出对话框。
const PATIENCE: Duration = Duration::from_secs(2);

#[derive(Default)]
pub struct Exit {
    page: Mutex<Option<Channel<Vec<RunView>>>>,
    shown: Mutex<Option<oneshot::Sender<()>>>,
    /// 正在等页面显示对话框。
    asking: tokio::sync::Mutex<()>,
}

impl Exit {
    /// 页面重新载入后会再次登记，换掉上一个。
    pub fn listen(&self, page: Channel<Vec<RunView>>) {
        *self.page.lock().unwrap() = Some(page);
    }

    /// 页面已经显示了对话框。
    pub fn shown(&self) {
        if let Some(reply) = self.shown.lock().unwrap().take() {
            let _ = reply.send(());
        }
    }

    /// 请页面显示对话框。返回 false 时要改用系统对话框。
    async fn ask(&self, runs: Vec<RunView>) -> bool {
        // 接连要求了两次，例如双击关闭按钮。由上一次负责，否则会再弹出一个系统对话框。
        let Ok(_asking) = self.asking.try_lock() else {
            return true;
        };
        let (reply, shown) = oneshot::channel();
        *self.shown.lock().unwrap() = Some(reply);
        let sent = {
            let page = self.page.lock().unwrap();
            page.as_ref().is_some_and(|page| page.send(runs).is_ok())
        };
        let answer = tokio::time::timeout(PATIENCE, shown);
        sent && matches!(answer.await, Ok(Ok(())))
    }
}

/// 用户想要退出。没有任务在运行时直接退出。
pub async fn request(app: AppHandle) {
    let runs = app.state::<Desk>().running().await;
    if runs.is_empty() {
        return finish(&app);
    }
    wake(&app);
    let names: Vec<_> = runs.iter().map(|run| run.name.clone()).collect();
    if app.state::<Exit>().ask(runs).await {
        return;
    }
    let Some(window) = app.get_webview_window(WINDOW) else {
        return;
    };
    let message = format!(
        "这些任务还在运行，退出前会先停止它们：\n\n{}",
        names.join("\n")
    );
    if dialogs::confirm(&window, &message, "停止并退出").await {
        quit(&app).await;
    }
}

/// 停止全部任务，然后退出。
pub async fn quit(app: &AppHandle) {
    app.state::<Desk>().close().await;
    finish(app);
}

/// 关掉唯一的窗口，应用随之退出。
///
/// 直接结束应用的话，WebView2 的进程还会停留一阵，这期间数据目录一直被占用。
fn finish(app: &AppHandle) {
    let window = app.get_webview_window(WINDOW);
    if !window.is_some_and(|window| window.destroy().is_ok()) {
        app.exit(0);
    }
}
