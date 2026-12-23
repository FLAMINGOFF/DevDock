//! DevDock 的本地核心。
//!
//! 这里不依赖 WebView，也不依赖 Tauri。界面只能通过 [`app::App`] 的用例访问磁盘、Git 和数据库。
//!
//! - [`domain`] 纯数据类型与匹配规则，不做任何 I/O。
//! - [`adapters`] 文件系统、Git、SQLite 等系统能力。
//! - [`app`] 用例。负责权限、边界复核、并发与扫描代数。
//! - [`sample`] 虚构样例的生成。

pub mod adapters;
pub mod app;
#[cfg(test)]
mod bindings;
pub mod domain;
pub mod error;
pub mod sample;

pub use app::App;
pub use error::{AppError, AppResult, ErrorCode};
