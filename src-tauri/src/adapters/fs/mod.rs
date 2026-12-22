//! 文件系统访问：位置键、边界复核和有界枚举。

pub mod discover;
pub mod listing;
pub mod watch;

use std::io;
use std::path::{Path, PathBuf};

use serde::Serialize;
use ts_rs::TS;

use crate::domain::location::PathKey;
use crate::error::{AppError, ErrorCode};

#[derive(Debug, thiserror::Error)]
pub enum FsError {
    #[error("找不到目录：{0}")]
    Missing(PathBuf),
    #[error("没有权限访问：{0}")]
    Denied(PathBuf),
    #[error("该位置已被替换成指向别处的链接：{0}")]
    Replaced(PathBuf),
    #[error("该位置不在已添加的工作区内：{0}")]
    OutOfScope(PathBuf),
    #[error("不是目录：{0}")]
    NotDirectory(PathBuf),
    #[error("路径含有无法表示的字符：{0}")]
    NotUnicode(PathBuf),
    #[error("读取失败：{path}（{source}）", path = path.display())]
    Io { path: PathBuf, source: io::Error },
}

impl FsError {
    fn from_io(path: &Path, source: io::Error) -> Self {
        let path = path.to_path_buf();
        match source.kind() {
            io::ErrorKind::NotFound => Self::Missing(path),
            io::ErrorKind::PermissionDenied => Self::Denied(path),
            io::ErrorKind::NotADirectory => Self::NotDirectory(path),
            _ => Self::Io { path, source },
        }
    }

    pub fn code(&self) -> ErrorCode {
        match self {
            Self::Missing(_) => ErrorCode::PathMissing,
            Self::Denied(_) => ErrorCode::AccessDenied,
            Self::Replaced(_) | Self::OutOfScope(_) => ErrorCode::OutOfScope,
            Self::NotDirectory(_) | Self::NotUnicode(_) => ErrorCode::InvalidInput,
            Self::Io { .. } => ErrorCode::Internal,
        }
    }
}

impl From<FsError> for AppError {
    fn from(error: FsError) -> Self {
        AppError::new(error.code(), error.to_string())
    }
}

/// 解析目录的规范位置。会跟随链接，因此返回值代表真实目录。
pub fn locate(dir: &Path) -> Result<PathKey, FsError> {
    let real = std::fs::canonicalize(dir).map_err(|error| FsError::from_io(dir, error))?;
    if !real.is_dir() {
        return Err(FsError::NotDirectory(dir.to_path_buf()));
    }
    PathKey::from_canonical(&real).ok_or(FsError::NotUnicode(real))
}

/// 使用已登记的目录前重新核实：它仍然存在、没有被换成链接，并且还在授权根内。
pub fn verify(root: &PathKey, stored: &PathKey) -> Result<PathBuf, FsError> {
    let actual = locate(stored.as_path())?;
    if !root.contains(&actual) {
        return Err(FsError::OutOfScope(stored.as_path().to_path_buf()));
    }
    if !same_place(stored, &actual) {
        return Err(FsError::Replaced(stored.as_path().to_path_buf()));
    }
    Ok(actual.as_path().to_path_buf())
}

/// 比较登记的键和系统刚返回的规范键。Windows 与 macOS 上，用户可能只改了目录名的大小写。
pub fn same_place(stored: &PathKey, actual: &PathKey) -> bool {
    stored == actual
        || (cfg!(any(windows, target_os = "macos")) && stored.differs_only_by_case(actual))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum Presence {
    Present,
    /// 上级可以访问，确认目录已不在原处。
    Missing,
    /// 磁盘未连接或没有权限，不能断定目录已删除。
    Unknown,
}

pub fn presence(root: &PathKey, key: &PathKey) -> Presence {
    match std::fs::metadata(key.as_path()) {
        Ok(meta) if meta.is_dir() => Presence::Present,
        Ok(_) => Presence::Missing,
        Err(error) if error.kind() == io::ErrorKind::NotFound && root.as_path().is_dir() => {
            Presence::Missing
        }
        Err(_) => Presence::Unknown,
    }
}
