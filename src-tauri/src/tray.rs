//! 托盘图标。只在窗口收起、任务仍在后台运行时出现，从这里回到窗口或退出。

use tauri::AppHandle;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

use crate::{exit, wake};

const ID: &str = "background";
const SHOW: &str = "show";
const QUIT: &str = "quit";

/// 菜单的点击由整个应用监听，只登记一次。跟着图标登记的话，窗口每收起一次就多一份，点一次会执行
/// 好几遍。
pub fn listen(app: &AppHandle) {
    app.on_menu_event(|app, event| match event.id().as_ref() {
        SHOW => wake(app),
        QUIT => {
            tauri::async_runtime::spawn(exit::request(app.clone()));
        }
        _ => {}
    });
}

pub fn create(app: &AppHandle) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, SHOW, "显示 DevDock", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, QUIT, "退出", true, None::<&str>)?;
    let mut tray = TrayIconBuilder::with_id(ID)
        .tooltip("DevDock · 任务在后台运行")
        .menu(&Menu::with_items(app, &[&show, &quit])?)
        .show_menu_on_left_click(false)
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                wake(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}

pub fn remove(app: &AppHandle) {
    app.remove_tray_by_id(ID);
}
