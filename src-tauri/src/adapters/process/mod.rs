//! 受管的进程树，以及本机端口的归属。
//!
//! 一次运行对应一棵进程树。等待、停止和回收都通过启动时得到的 [`ProcessTree`] 进行，这里
//! 没有按编号结束进程的入口。

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as platform;

#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as platform;

use std::io::{self, Read};
use std::path::Path;
use std::sync::Arc;

use crate::domain::run::Listener;

/// 当前系统的实现。
pub fn system() -> Arc<dyn ProcessSupervisor> {
    Arc::new(platform::System)
}

pub struct Launch<'a> {
    /// 可执行程序的绝对路径。
    pub program: &'a Path,
    pub args: &'a [String],
    pub dir: &'a Path,
}

pub struct Launched {
    pub tree: Arc<dyn ProcessTree>,
    pub stdout: Box<dyn Read + Send>,
    pub stderr: Box<dyn Read + Send>,
}

#[derive(Debug, thiserror::Error)]
pub enum LaunchError {
    #[error("程序没有启动：{0}")]
    Create(io::Error),
    /// 进程没能纳入受管的进程树，此时它还没有执行过任何代码，已经结束。
    #[error("系统不允许管理这个程序的进程，已放弃启动：{0}")]
    Manage(io::Error),
}

pub trait ProcessSupervisor: Send + Sync {
    /// 启动程序。它和它之后创建的进程同属一棵进程树。标准输入为空。
    fn launch(&self, launch: &Launch<'_>) -> Result<Launched, LaunchError>;

    /// 正在监听这个端口的程序。
    fn listeners(&self, port: u16) -> io::Result<Vec<Listener>>;

    /// 程序文件名，只用于显示。
    fn program_name(&self, pid: u32) -> Option<String>;
}

/// 丢弃最后一个引用时，仍在运行的成员随之结束。
pub trait ProcessTree: Send + Sync {
    /// 等待最初启动的进程退出并返回退出码，会阻塞当前线程。可以重复调用。
    fn wait(&self) -> io::Result<Option<i32>>;

    /// 请求程序自行退出。返回假表示没有办法转达这个请求。
    fn interrupt(&self) -> bool;

    /// 立即结束全部成员。
    fn kill(&self) -> io::Result<()>;

    /// 仍在运行的成员。
    fn members(&self) -> io::Result<Vec<u32>>;
}
