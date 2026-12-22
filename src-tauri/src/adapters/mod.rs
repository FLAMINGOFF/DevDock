//! 系统能力。平台差异收在这一层，业务层只见到窄接口。

pub mod clock;
pub mod editor;
pub mod fs;
pub mod git;
pub mod health;
pub mod process;
pub mod programs;
pub mod sqlite;
