//! 统一错误。界面只依据 `code` 决定下一步，不解析 `message`。

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::Value;
use ts_rs::TS;

pub type AppResult<T> = Result<T, AppError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, TS)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    /// 操作系统拒绝访问。
    AccessDenied,
    /// 位置不在用户选定的根目录内，或目录已被替换成链接。
    OutOfScope,
    /// 目录或文件不存在。
    PathMissing,
    /// 用户尚未许可读取该项目的 Git 状态。
    GitNotAllowed,
    /// 没有可用的系统 Git。
    GitMissing,
    /// Git 版本过旧，缺少所需参数。
    GitUnsupported,
    /// Git 因目录所有者不同而拒绝读取。
    GitUntrusted,
    GitTimeout,
    GitFailed,
    /// 单次输出超过上限。
    GitTooLarge,
    NotARepository,
    /// 仓库里还没有提交。
    NoCommits,
    /// 仓库身份和记录不一致。
    RepoChanged,
    /// 短号无法唯一指向一个提交。
    AmbiguousRev,
    /// 本地没有这个提交。
    UnknownRev,
    /// 用户看到的内容已过期，需要刷新后重试。
    Stale,
    NotFound,
    InvalidInput,
    Cancelled,
    /// 还没有选定编辑器。
    EditorNotSet,
    /// 系统无法监听该目录，只能手动刷新。
    WatchFailed,
    StoreFailed,
    Internal,
}

#[derive(Debug, Clone, thiserror::Error, Serialize, TS)]
#[error("{message}")]
#[serde(rename_all = "camelCase")]
pub struct AppError {
    pub code: ErrorCode,
    pub message: String,
    /// 不改变输入、直接重试是否可能成功。
    pub retryable: bool,
    #[ts(type = "Record<string, unknown>")]
    pub context: BTreeMap<String, Value>,
}

impl AppError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        let retryable = matches!(
            code,
            ErrorCode::GitTimeout
                | ErrorCode::StoreFailed
                | ErrorCode::Stale
                | ErrorCode::Cancelled
        );
        Self {
            code,
            message: message.into(),
            retryable,
            context: BTreeMap::new(),
        }
    }

    pub fn with(mut self, key: &str, value: impl Into<Value>) -> Self {
        self.context.insert(key.to_owned(), value.into());
        self
    }

    pub fn not_found(what: &str) -> Self {
        Self::new(
            ErrorCode::NotFound,
            format!("找不到{what}，可能已被移除。请刷新后重试。"),
        )
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::InvalidInput, message)
    }
}

/// 应用自己管理的文件读写失败。用户目录的访问错误由 `adapters::fs` 给出更具体的说明。
impl From<std::io::Error> for AppError {
    fn from(error: std::io::Error) -> Self {
        let code = match error.kind() {
            std::io::ErrorKind::PermissionDenied => ErrorCode::AccessDenied,
            std::io::ErrorKind::NotFound => ErrorCode::PathMissing,
            _ => ErrorCode::Internal,
        };
        Self::new(code, format!("文件读写失败：{error}"))
    }
}
