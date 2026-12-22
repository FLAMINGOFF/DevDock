//! DevDock 桌面应用。
//!
//! 这里只有窗口、系统对话框和命令入口。所有判断都在 `devdock_core` 里完成。

// 正式版不附带控制台窗口。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod desk;
mod dialogs;

use tauri::webview::NewWindowResponse;
use tauri::{AppHandle, Manager, RunEvent, Url, WebviewUrl, WebviewWindowBuilder};

use desk::Desk;

const WINDOW: &str = "main";
/// 指定参数会替换掉默认值，所以把默认值也写上。
const BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection";

fn main() {
    tauri::Builder::default()
        // 必须最先注册：再次启动时唤醒已有窗口，不产生第二个实例。
        .plugin(tauri_plugin_single_instance::init(|app, _, _| wake(app)))
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(commands::handler())
        .setup(|app| {
            let data = match std::env::var_os("DEVDOCK_DATA_DIR") {
                Some(dir) => std::path::absolute(dir)?,
                None => app.path().app_local_data_dir()?,
            };
            let mut window = WebviewWindowBuilder::new(app, WINDOW, WebviewUrl::default())
                .title("DevDock")
                .inner_size(1180.0, 780.0)
                .min_inner_size(400.0, 480.0)
                .data_directory(data.clone())
                .on_navigation(is_own_page)
                .on_new_window(|_, _| NewWindowResponse::Deny);
            if let Some(port) = debug_port() {
                window = window.additional_browser_args(&format!(
                    "{BROWSER_ARGS} --remote-debugging-port={port}"
                ));
            }
            app.manage(Desk::new(data));
            window.build()?;
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("无法启动界面")
        .run(|app, event| {
            if let RunEvent::Exit = event {
                tauri::async_runtime::block_on(app.state::<Desk>().close());
            }
        });
}

/// 端到端测试通过这个端口驱动 WebView2。只有调试版可以打开。
fn debug_port() -> Option<u16> {
    if !cfg!(debug_assertions) {
        return None;
    }
    std::env::var("DEVDOCK_DEBUG_PORT").ok()?.parse().ok()
}

fn wake(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(WINDOW) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// 窗口只能停留在应用自带的页面上，资料里的链接不会把它带到别处。
fn is_own_page(url: &Url) -> bool {
    match url.scheme() {
        "tauri" => url.host_str() == Some("localhost"),
        "http" | "https" if url.host_str() == Some("tauri.localhost") => true,
        "http" => tauri::is_dev() && url.host_str() == Some("localhost"),
        _ => false,
    }
}
