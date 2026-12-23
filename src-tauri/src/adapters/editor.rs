//! 用户选定的编辑器。只传入一个已核实的路径，不拼接命令行。

use std::path::{Path, PathBuf};
use std::process::Stdio;

use super::programs;
use crate::error::{AppError, AppResult, ErrorCode};

/// 在常见位置找到的编辑器，供用户一键选用。
pub fn installed() -> Vec<PathBuf> {
    let known: &[(&str, &str)] = &[
        ("LocalAppData", r"Programs\Microsoft VS Code\Code.exe"),
        ("ProgramFiles", r"Microsoft VS Code\Code.exe"),
        ("LocalAppData", r"Programs\cursor\Cursor.exe"),
        ("LocalAppData", r"Programs\Zed\Zed.exe"),
        ("ProgramFiles", r"Sublime Text\sublime_text.exe"),
        ("ProgramFiles", r"Notepad++\notepad++.exe"),
    ];
    let windows = known
        .iter()
        .filter(|_| cfg!(windows))
        .filter_map(|(variable, rest)| Some(PathBuf::from(std::env::var_os(variable)?).join(rest)));
    let unix = ["/usr/bin/code", "/usr/local/bin/code", "/usr/bin/zed"]
        .into_iter()
        .filter(|_| cfg!(unix))
        .map(PathBuf::from);
    windows.chain(unix).filter(|path| path.is_file()).collect()
}

/// 用编辑器打开目录或文件。编辑器独立运行，不随 DevDock 退出。
pub fn launch(program: &Path, target: &Path) -> AppResult<()> {
    programs::check(program)?;
    tokio::process::Command::new(program)
        .arg(target)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(drop)
        .map_err(|error| AppError::new(ErrorCode::Internal, format!("编辑器没有启动：{error}")))
}
