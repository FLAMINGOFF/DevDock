//! 本机可执行程序的位置。

use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use crate::error::{AppError, AppResult, ErrorCode};

/// 在 PATH 里寻找程序，名称不含后缀。Windows 只找 `.exe`。
pub fn on_path(name: &str) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths)
        // 相对条目会随工作目录变化，不能用来定位可执行文件。
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(file_name(name)))
        .find(|candidate| candidate.is_file())
}

pub fn file_name(name: &str) -> String {
    if cfg!(windows) && !is_exe(Path::new(name)) {
        format!("{name}.exe")
    } else {
        name.to_owned()
    }
}

/// 只接受可以直接运行的程序。脚本需要命令解释器，参数转义规则不同，因此不支持。
pub fn check(program: &Path) -> AppResult<()> {
    if !program.is_absolute() || !program.is_file() {
        return Err(AppError::new(
            ErrorCode::ProgramMissing,
            format!("找不到程序：{}", program.display()),
        ));
    }
    if cfg!(windows) && !is_exe(program) {
        return Err(AppError::invalid(
            "请选择 .exe 程序。.cmd 和 .bat 脚本要经过命令解释器，DevDock 不直接运行它们。",
        ));
    }
    Ok(())
}

fn is_exe(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"))
}

/// 用来发现程序文件在预览之后被替换过。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FileStamp {
    pub size: u64,
    pub modified_ms: Option<i64>,
}

pub fn stamp(file: &Path) -> std::io::Result<FileStamp> {
    let meta = std::fs::metadata(file)?;
    let since_epoch = |time: std::time::SystemTime| time.duration_since(UNIX_EPOCH).ok();
    Ok(FileStamp {
        size: meta.len(),
        modified_ms: meta
            .modified()
            .ok()
            .and_then(since_epoch)
            .map(|elapsed| elapsed.as_millis() as i64),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_existing_programs_are_accepted() {
        let temp = tempfile::tempdir().unwrap();
        let program = temp.path().join("code.exe");
        assert_eq!(check(&program).unwrap_err().code, ErrorCode::ProgramMissing);
        std::fs::write(&program, "").unwrap();
        assert!(check(&program).is_ok());
        assert!(check(temp.path()).is_err());
        assert!(check(Path::new("code")).is_err());

        let script = temp.path().join("code.cmd");
        std::fs::write(&script, "").unwrap();
        assert_eq!(check(&script).is_err(), cfg!(windows));
    }
}
