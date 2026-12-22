//! 用户选定的编辑器。只传入一个已核实的路径，不拼接命令行。

use std::path::{Path, PathBuf};
use std::process::Stdio;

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

/// 只接受可以直接运行的程序。脚本需要命令解释器，参数转义规则不同，因此不支持。
pub fn check(program: &Path) -> AppResult<()> {
    if !program.is_absolute() || !program.is_file() {
        return Err(AppError::new(
            ErrorCode::PathMissing,
            format!("找不到编辑器：{}", program.display()),
        ));
    }
    let executable = program
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"));
    if cfg!(windows) && !executable {
        return Err(AppError::invalid("请选择编辑器的 .exe 程序。"));
    }
    Ok(())
}

/// 用编辑器打开目录或文件。编辑器独立运行，不随 DevDock 退出。
pub fn launch(program: &Path, target: &Path) -> AppResult<()> {
    check(program)?;
    tokio::process::Command::new(program)
        .arg(target)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(drop)
        .map_err(|error| AppError::new(ErrorCode::Internal, format!("编辑器没有启动：{error}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_existing_programs_are_accepted() {
        let temp = tempfile::tempdir().unwrap();
        let missing = temp.path().join("code.exe");
        assert_eq!(check(&missing).unwrap_err().code, ErrorCode::PathMissing);
        std::fs::write(&missing, "").unwrap();
        assert!(check(&missing).is_ok());
        assert!(check(temp.path()).is_err());
        assert!(check(Path::new("code")).is_err());

        let script = temp.path().join("code.cmd");
        std::fs::write(&script, "").unwrap();
        assert_eq!(check(&script).is_err(), cfg!(windows));
    }
}
