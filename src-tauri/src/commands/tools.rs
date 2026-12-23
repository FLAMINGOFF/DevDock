//! 本机工具、打开位置和样例。

use std::path::{Path, PathBuf};

use devdock_core::app::{OpenTarget, Tools, editor_not_set};
use devdock_core::{AppError, AppResult, ErrorCode};
use serde::Deserialize;
use tauri::{State, WebviewWindow};

use crate::desk::{Desk, Space};
use crate::dialogs;

type Shared<'a> = State<'a, Desk>;

/// 留给资源管理器列出一个目录的时间。实测两万个文件的目录也在 0.4 秒以内列完。
#[cfg(windows)]
const LISTING: std::time::Duration = std::time::Duration::from_millis(500);

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OpenAction {
    /// 在文件管理器中显示。
    Reveal,
    /// 用选定的编辑器打开。
    Edit,
}

/// 只接受已登记对象的编号，由核心重新核实后得到真实路径。
#[tauri::command]
pub async fn open_target(
    desk: Shared<'_>,
    space: Space,
    target: OpenTarget,
    action: OpenAction,
) -> AppResult<()> {
    let app = desk.app(space).await?;
    match action {
        OpenAction::Reveal => reveal(app.resolve_target(&target).await?).await,
        OpenAction::Edit => {
            // 编辑器设置只保存一份，样例也使用它。
            let editor = desk.app(Space::Local).await?.editor().await?;
            let editor = editor.ok_or_else(editor_not_set)?;
            app.open_in_editor(&editor, &target).await
        }
    }
}

#[tauri::command]
pub async fn tools(desk: Shared<'_>) -> AppResult<Tools> {
    desk.app(Space::Local).await?.tools().await
}

#[tauri::command]
pub async fn pick_git(window: WebviewWindow, desk: Shared<'_>) -> AppResult<Tools> {
    if let Some(program) = dialogs::pick_program(&window, "选择 Git 程序").await? {
        desk.use_git(Some(program)).await?;
    }
    tools(desk).await
}

#[tauri::command]
pub async fn reset_git(desk: Shared<'_>) -> AppResult<Tools> {
    desk.use_git(None).await?;
    tools(desk).await
}

#[tauri::command]
pub async fn pick_editor(window: WebviewWindow, desk: Shared<'_>) -> AppResult<Tools> {
    if let Some(program) = dialogs::pick_program(&window, "选择编辑器程序").await? {
        let app = desk.app(Space::Local).await?;
        app.set_editor(Some(&program)).await?;
    }
    tools(desk).await
}

/// 选用在常见位置找到的编辑器，或取消选择。
#[tauri::command]
pub async fn use_editor(desk: Shared<'_>, program: Option<String>) -> AppResult<Tools> {
    let app = desk.app(Space::Local).await?;
    if let Some(program) = &program
        && !app.tools().await?.editors.contains(program)
    {
        return Err(AppError::invalid("请从列表中选择，或手工指定编辑器。"));
    }
    app.set_editor(program.as_deref().map(Path::new)).await?;
    tools(desk).await
}

#[tauri::command]
pub async fn open_sample(desk: Shared<'_>) -> AppResult<()> {
    desk.open_sample(false).await
}

/// 丢弃样例里的全部改动并重新生成。真实工作区不受影响。
#[tauri::command]
pub async fn reset_sample(desk: Shared<'_>) -> AppResult<()> {
    desk.open_sample(true).await
}

#[tauri::command]
pub async fn open_data_folder(desk: Shared<'_>) -> AppResult<()> {
    reveal(desk.data().to_path_buf()).await
}

/// 目录直接打开，文件在所在目录中选中。不会用默认程序运行文件。
async fn reveal(path: PathBuf) -> AppResult<()> {
    tokio::task::spawn_blocking(move || {
        if path.is_dir() {
            return tauri_plugin_opener::open_path(&path, None::<&str>);
        }
        tauri_plugin_opener::reveal_item_in_dir(&path)?;
        // 资源管理器没有列出过的目录，第一次只会打开，不会选中文件。等它列完再选一次，用的还是
        // 刚才的窗口。
        #[cfg(windows)]
        {
            std::thread::sleep(LISTING);
            let _ = tauri_plugin_opener::reveal_item_in_dir(&path);
        }
        Ok(())
    })
    .await
    .map_err(|error| error.to_string())
    .and_then(|result| result.map_err(|error| error.to_string()))
    .map_err(|error| AppError::new(ErrorCode::Internal, format!("文件管理器没有打开：{error}")))
}
