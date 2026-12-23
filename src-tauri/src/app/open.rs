//! 打开位置前的核实。
//!
//! 界面只能指定已登记对象的编号，最多再加一个相对路径。这里重新核对对象归属和目录边界，
//! 返回可以交给文件管理器或编辑器的真实路径。

use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::access::verify_in_roots;
use super::{App, blocking};
use crate::adapters::fs::listing::{MAX_PREVIEW_BYTES, TextPreview, read_text};
use crate::domain::ids::{MaterialId, ProjectId, WorktreeId};
use crate::error::{AppError, AppResult, ErrorCode};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum OpenTarget {
    Project {
        project_id: ProjectId,
        file: Option<String>,
    },
    Worktree {
        project_id: ProjectId,
        worktree_id: WorktreeId,
        file: Option<String>,
    },
    Material {
        project_id: ProjectId,
        material_id: MaterialId,
        file: Option<String>,
    },
}

impl App {
    /// 复核对象仍然存在、仍在授权范围内，返回真实路径。
    pub async fn resolve_target(&self, target: &OpenTarget) -> AppResult<PathBuf> {
        let (key, file) = match target {
            OpenTarget::Project { project_id, file } => {
                (self.store.project(project_id).await?.key, file)
            }
            OpenTarget::Worktree {
                project_id,
                worktree_id,
                file,
            } => {
                let tree = self.store.worktree(worktree_id).await?;
                if &tree.project_id != project_id {
                    return Err(AppError::new(
                        ErrorCode::OutOfScope,
                        "这个工作树不属于当前项目。",
                    ));
                }
                (tree.key, file)
            }
            OpenTarget::Material {
                project_id,
                material_id,
                file,
            } => (self.store.link(project_id, material_id).await?.key, file),
        };
        let dir = verify_in_roots(&self.store.roots().await?, &key).await?;
        match file {
            Some(file) => file_in(dir, file).await,
            None => Ok(dir),
        }
    }

    /// 预览资料或普通目录里的文本文件。内容只返回给界面显示，不保存。
    pub async fn preview_file(&self, target: &OpenTarget) -> AppResult<TextPreview> {
        let path = self.resolve_target(target).await?;
        blocking(move || {
            if !path.is_file() {
                return Err(AppError::invalid("只能预览文件。"));
            }
            read_text(&path, MAX_PREVIEW_BYTES)?.ok_or_else(|| {
                AppError::invalid("这不是文本文件，请在文件管理器中用合适的程序打开。")
            })
        })
        .await
    }
}

/// 解析目录内的相对路径。拒绝绝对路径、上级目录，以及经由链接跳出目录的情况。
pub(super) async fn file_in(dir: PathBuf, relative: &str) -> AppResult<PathBuf> {
    let written = Path::new(relative);
    let plain = written
        .components()
        .all(|part| matches!(part, Component::Normal(_)));
    let odd = |c: char| c == '\\' || c == ':' || c.is_control();
    if relative.trim().is_empty() || !plain || (cfg!(windows) && relative.contains(odd)) {
        return Err(AppError::invalid("文件位置无效。"));
    }
    let wanted = within(&dir, relative);
    blocking(move || {
        let actual = std::fs::canonicalize(&wanted).map_err(|error| {
            AppError::new(
                AppError::from(error).code,
                format!("找不到文件：{}", wanted.display()),
            )
        })?;
        let base = std::fs::canonicalize(&dir)?;
        if !actual.starts_with(&base) {
            return Err(AppError::new(
                ErrorCode::OutOfScope,
                "这个文件经由链接指向目录之外，没有打开。",
            ));
        }
        Ok(wanted)
    })
    .await
}

/// 从 `dir` 起逐级进入 `relative`。一次接上的话，Windows 上得到的路径会夹杂 `/`。
pub(super) fn within(dir: &Path, relative: &str) -> PathBuf {
    let mut path = dir.to_path_buf();
    path.extend(Path::new(relative));
    path
}
