//! DevDock 桌面应用。
//!
//! 这里只有窗口、系统对话框和命令入口。所有判断都在 `devdock_core` 里完成。

// 正式版不附带控制台窗口。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod desk;
mod dialogs;
mod exit;
#[cfg(windows)]
mod tray;

use tauri::webview::NewWindowResponse;
use tauri::{AppHandle, Manager, RunEvent, Url, WebviewUrl, WebviewWindowBuilder, WindowEvent};

use desk::{Desk, Space};
use exit::Exit;

const WINDOW: &str = "main";
/// 指定参数会替换掉默认值，所以把默认值也写上。
const BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection";

fn main() {
    tauri::Builder::default()
        // 必须最先注册：再次启动时唤醒已有窗口，不产生第二个实例。
        .plugin(tauri_plugin_single_instance::init(|app, _, _| wake(app)))
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(commands::handler())
        .on_window_event(|window, event| {
            // 关闭窗口就是退出，但要先确认没有任务在运行。
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                tauri::async_runtime::spawn(exit::request(window.app_handle().clone()));
            }
        })
        .manage(Exit::default())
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
            #[cfg(windows)]
            if let Some(color) = page_color() {
                window = window.background_color(color);
            }
            if let Some(port) = debug_port() {
                window = window.additional_browser_args(&format!(
                    "{BROWSER_ARGS} --remote-debugging-port={port}"
                ));
            }
            app.manage(Desk::new(data));
            #[cfg(windows)]
            tray::listen(app.handle());
            // 打开窗口要几百毫秒，同时打开数据文件，页面一来就能取到。打不开时页面会再试一次并
            // 说明原因。
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let _ = handle.state::<Desk>().app(Space::Local).await;
            });
            let window = window.build()?;
            // Windows 的任务栏在窗口出现时取一次图标。这时 WebView2 还在启动，窗口可能来不及回答，
            // 任务栏上就一直是通用图标。启动好之后再设一次，任务栏会重新取。
            if let Some(icon) = app.default_window_icon() {
                window.set_icon(icon.clone())?;
            }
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

/// 当前系统配色下页面的底色，与 `ui/src/app/theme.css` 里的 `--base` 一致。
///
/// WebView2 启动时窗口还是空的，开机后第一次打开会持续几秒。先填上这个颜色，深色界面就不会先白
/// 一阵。
#[cfg(windows)]
fn page_color() -> Option<tauri::window::Color> {
    use tauri::window::Color;
    use windows::UI::ViewManagement::{UIColorType, UISettings};

    let system = UISettings::new().and_then(|it| it.GetColorValue(UIColorType::Background));
    // 浅色时是白色，深色时是黑色。
    Some(match system.ok()?.G {
        0..128 => Color(0x18, 0x1b, 0x22, 0xff),
        _ => Color(0xff, 0xff, 0xff, 0xff),
    })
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
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
    #[cfg(windows)]
    tray::remove(app);
}

/// 收起窗口，任务继续运行。
fn hide(app: &AppHandle) -> tauri::Result<()> {
    let Some(window) = app.get_webview_window(WINDOW) else {
        return Ok(());
    };
    #[cfg(windows)]
    {
        // 先有图标再隐藏窗口，否则就没有办法把窗口找回来。
        tray::create(app)?;
        window.hide()
    }
    // 别的系统没有托盘图标，留在任务栏里。
    #[cfg(not(windows))]
    window.minimize()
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
