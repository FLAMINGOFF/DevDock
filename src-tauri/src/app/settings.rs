//! 本机工具：Git 与编辑器。位置由用户在系统对话框里选定，或从常见安装位置里选用。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::App;
use super::open::OpenTarget;
use crate::adapters::git::GitReader;
use crate::adapters::sqlite::ProjectStore;
use crate::adapters::{editor, programs};
use crate::domain::task::check_tool_name;
use crate::error::{AppError, AppResult, ErrorCode};

const GIT: &str = "git";
const EDITOR: &str = "editor";
/// 任务用到的本机工具：名称对应用户确认过的程序。
const TOOLS: &str = "tools";

#[derive(Serialize, Deserialize)]
struct Program {
    path: PathBuf,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Tools {
    pub git: GitTool,
    /// 用户选定的编辑器。
    pub editor: Option<String>,
    /// 在常见位置找到的编辑器。
    pub editors: Vec<String>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct GitTool {
    /// 正在使用的程序。没有找到时为空。
    pub program: Option<String>,
    /// 由用户指定，而不是自动找到的。
    pub custom: bool,
    pub version: Option<String>,
    /// 不能使用的原因。
    pub issue: Option<AppError>,
}

/// 用户指定的 Git 位置。为空时自动寻找。
pub async fn git_program(store: &ProjectStore) -> AppResult<Option<PathBuf>> {
    let stored: Option<Program> = store.setting(GIT).await?;
    Ok(stored.map(|program| program.path))
}

impl App {
    pub async fn tools(&self) -> AppResult<Tools> {
        let git = self.git();
        let (version, issue) = match git.version().await {
            Ok(version) => (Some(version.to_string()), None),
            Err(error) => (None, Some(error.into())),
        };
        let text = |path: PathBuf| path.to_string_lossy().into_owned();
        Ok(Tools {
            git: GitTool {
                program: git.program().map(|path| text(path.to_path_buf())),
                custom: git_program(&self.store).await?.is_some(),
                version,
                issue,
            },
            editor: self.editor().await?.map(text),
            editors: editor::installed().into_iter().map(text).collect(),
        })
    }

    /// 改用另一个 Git。它必须能够运行并且版本足够新，否则保持原来的设置。
    pub async fn use_git(&self, custom: Option<&Path>, git: Arc<dyn GitReader>) -> AppResult<()> {
        if custom.is_some() {
            git.version().await?;
        }
        self.put_program(GIT, custom).await?;
        self.replace_git(git);
        Ok(())
    }

    pub async fn editor(&self) -> AppResult<Option<PathBuf>> {
        let stored: Option<Program> = self.store.setting(EDITOR).await?;
        Ok(stored.map(|program| program.path))
    }

    pub async fn set_editor(&self, program: Option<&Path>) -> AppResult<()> {
        if let Some(program) = program {
            programs::check(program)?;
        }
        self.put_program(EDITOR, program).await
    }

    /// 用选定的编辑器打开已登记的位置。
    pub async fn open_in_editor(&self, editor: &Path, target: &OpenTarget) -> AppResult<()> {
        let path = self.resolve_target(target).await?;
        editor::launch(editor, &path)
    }

    /// 用户在这台电脑上确认过的工具位置。
    pub async fn tool(&self, name: &str) -> AppResult<Option<PathBuf>> {
        Ok(self.tool_paths().await?.remove(name))
    }

    pub async fn set_tool(&self, name: &str, program: &Path) -> AppResult<()> {
        check_tool_name(name).map_err(AppError::invalid)?;
        programs::check(program)?;
        let mut tools = self.tool_paths().await?;
        tools.insert(name.to_owned(), program.to_path_buf());
        Ok(self.store.put_setting(TOOLS, Some(&tools)).await?)
    }

    /// 确认使用在 PATH 里找到的程序。位置在这里重新查找，不由界面传入。
    pub async fn use_found_tool(&self, name: &str) -> AppResult<()> {
        let found = programs::on_path(name).ok_or_else(|| {
            AppError::new(
                ErrorCode::ProgramMissing,
                format!("PATH 里没有找到 {name}，请手工选择它的位置。"),
            )
        })?;
        self.set_tool(name, &found).await
    }

    async fn tool_paths(&self) -> AppResult<BTreeMap<String, PathBuf>> {
        Ok(self.store.setting(TOOLS).await?.unwrap_or_default())
    }

    async fn put_program(&self, key: &'static str, program: Option<&Path>) -> AppResult<()> {
        let program = program.map(|path| Program {
            path: path.to_path_buf(),
        });
        Ok(self.store.put_setting(key, program.as_ref()).await?)
    }
}

/// 还没有选定编辑器。界面据此引导用户去选择。
pub fn editor_not_set() -> AppError {
    AppError::new(
        ErrorCode::EditorNotSet,
        "还没有选定编辑器。请先在设置中选择一个。",
    )
}
