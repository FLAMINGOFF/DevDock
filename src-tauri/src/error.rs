//! 统一错误。界面只依据 `code` 决定下一步，不解析 `message`。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

pub type AppResult<T> = Result<T, AppError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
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
    /// 任务要用的程序还没有生成，或这台电脑上没有确认过它的位置。
    ProgramMissing,
    /// 程序存在，但系统没有把它启动起来。
    LaunchFailed,
    /// 端口已被占用。
    PortBusy,
    /// 预览之后内容有变化，或预览已经过期，需要重新核对。
    PlanChanged,
    /// 任务还在运行，先停止才能继续。
    RunActive,
    /// 运行已经结束，或不是由当前这次 DevDock 启动的。
    RunFinished,
    /// 服务没有被要求停止，却自己退出了。
    ServiceExited,
    StoreFailed,
    Internal,
}

impl ErrorCode {
    /// 与界面看到的写法相同，例如 `PORT_BUSY`。
    pub fn name(self) -> String {
        match serde_json::to_value(self) {
            Ok(Value::String(name)) => name,
            _ => unreachable!("错误代码总是文字"),
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        serde_json::from_value(name.into()).ok()
    }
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
