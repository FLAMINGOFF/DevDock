//! 任务模板：一个可执行程序加参数数组。
//!
//! 模板里没有命令行字符串，也就没有管道、重定向和变量展开。唯一的占位符是整数端口。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

use super::ids::{ProjectId, TaskId, WorktreeId};

const VERSION: u32 = 1;
const PORT: &str = "{port}";

const MAX_NAME: usize = 80;
const MAX_PATH: usize = 260;
const MAX_ARGS: usize = 100;
/// Windows 的命令行最多 32,767 个字符，这里给程序路径和转义留出余量。
const MAX_ARGS_CHARS: usize = 16_000;
const MAX_FIELDS: usize = 20;
const MAX_TIMEOUT_MS: u64 = 600_000;

/// 已保存的任务。每次修改版本号加一，旧的预览随之失效。
#[derive(Debug, Clone, PartialEq)]
pub struct Task {
    pub id: TaskId,
    pub project_id: ProjectId,
    /// 为空代表项目根目录。
    pub worktree_id: Option<WorktreeId>,
    pub name: String,
    /// 内容不能使用时，任务照样列出，但只能修复或删除。
    pub spec: Result<TaskSpec, BrokenSpec>,
    pub revision: u32,
}

/// 保存过、但现在不能使用的模板，例如来自早期的草案。用户保存新的内容之前，原文一直留在数据库里。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct BrokenSpec {
    pub reason: String,
    /// 原文，供用户照着重新填写。
    pub stored: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskSpec {
    pub v: u32,
    pub kind: TaskKind,
    pub program: Program,
    /// 相对任务目录的位置，`/` 分隔。`.` 表示任务目录自身。
    pub cwd: String,
    pub args: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready: Option<Ready>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum TaskKind {
    /// 运行到结束，按退出码判定。
    Once,
    /// 一直运行到主动停止。
    Service,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "origin", rename_all = "camelCase", deny_unknown_fields)]
pub enum Program {
    /// 任务目录里的程序，例如构建结果。
    Worktree { path: String },
    /// 本机工具。模板只记名称，位置由用户在这台电脑上确认。
    Tool { name: String },
}

/// 服务怎样才算就绪。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Ready {
    /// 向本机回环地址上的任务端口发送 GET 请求。
    Http {
        path: String,
        status: u16,
        /// 响应是 JSON 对象，并且这些字段等于给定的值。
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        #[ts(type = "Record<string, string | number | boolean | null>")]
        json_equals: BTreeMap<String, Value>,
        /// 启动多久之后仍不符合，就标为未就绪。
        timeout_ms: u64,
    },
}

impl TaskSpec {
    /// 在任务目录里运行、不使用端口的模板。
    pub fn new(kind: TaskKind, program: Program, args: Vec<String>) -> Self {
        Self {
            v: VERSION,
            kind,
            program,
            cwd: ".".into(),
            args,
            port: None,
            ready: None,
        }
    }

    /// 读出保存过的模板。不认识的内容不去猜它的意思，说明原因后交给用户。
    pub fn read(stored: &str) -> Result<Self, BrokenSpec> {
        let value: Value = serde_json::from_str(stored).unwrap_or_default();
        let found = match value.get("v").and_then(Value::as_u64) {
            Some(version) if version != u64::from(VERSION) => Err(unsupported(version)),
            _ => serde_json::from_value::<Self>(value)
                .map_err(|_| "保存的内容不是 DevDock 认识的任务格式。".to_owned()),
        };
        found
            .and_then(|spec| spec.check().map(|()| spec))
            .map_err(|reason| BrokenSpec {
                reason,
                stored: stored.to_owned(),
            })
    }

    /// 检查模板自身是否完整。目录、程序是否存在要到预览时才知道。
    pub fn check(&self) -> Result<(), String> {
        if self.v != VERSION {
            return Err(unsupported(self.v.into()));
        }
        match &self.program {
            Program::Worktree { path } => check_relative(path, "程序位置")?,
            Program::Tool { name } => check_tool_name(name)?,
        }
        if self.cwd != "." {
            check_relative(&self.cwd, "工作目录")?;
        }
        self.check_args()?;
        if self.kind == TaskKind::Once && (self.port.is_some() || self.ready.is_some()) {
            return Err("一次性任务不使用端口和就绪检查。".into());
        }
        if self.port == Some(0) {
            return Err("端口需要在 1 到 65535 之间。".into());
        }
        match &self.ready {
            Some(ready) if self.port.is_some() => ready.check(),
            Some(_) => Err("就绪检查需要先填写端口。".into()),
            None => Ok(()),
        }
    }

    fn check_args(&self) -> Result<(), String> {
        let total: usize = self.args.iter().map(|arg| arg.chars().count()).sum();
        if self.args.len() > MAX_ARGS || total > MAX_ARGS_CHARS {
            return Err(format!(
                "参数太多。最多 {MAX_ARGS} 个，合计 {MAX_ARGS_CHARS} 个字符。"
            ));
        }
        if self.args.iter().any(|arg| arg.contains('\0')) {
            return Err("参数里有无法传递的字符。".into());
        }
        if self.port.is_none() && self.maps_port() {
            return Err(format!("参数里用到了 {PORT}，请填写端口。"));
        }
        Ok(())
    }

    /// 参数里有端口占位符。没有时不知道怎样让程序换端口，只能手工修改参数。
    pub fn maps_port(&self) -> bool {
        self.args.iter().any(|arg| arg.contains(PORT))
    }

    /// 实际传给程序的参数。占位符只会换成整数。
    pub fn arguments(&self, port: Option<u16>) -> Vec<String> {
        let Some(port) = port else {
            return self.args.clone();
        };
        let port = port.to_string();
        self.args
            .iter()
            .map(|arg| arg.replace(PORT, &port))
            .collect()
    }

    /// 写成一行命令，只用于显示。真正启动时直接传递参数数组，不经过这种写法。
    pub fn command_line(&self, port: Option<u16>) -> String {
        let program = match &self.program {
            Program::Tool { name } => name.clone(),
            Program::Worktree { path } if cfg!(windows) => {
                format!(r".\{}", path.replace('/', r"\"))
            }
            Program::Worktree { path } => format!("./{path}"),
        };
        let mut line = quoted(&program);
        for arg in self.arguments(port) {
            line.push(' ');
            line.push_str(&quoted(&arg));
        }
        line
    }
}

fn unsupported(version: u64) -> String {
    format!("不支持的任务格式版本：{version}。")
}

fn quoted(text: &str) -> String {
    if !text.is_empty() && !text.contains(|c: char| c.is_whitespace() || c == '"') {
        return text.to_owned();
    }
    format!("\"{}\"", text.replace('"', "\\\""))
}

impl Ready {
    fn check(&self) -> Result<(), String> {
        let Self::Http {
            path,
            status,
            json_equals,
            timeout_ms,
        } = self;
        let plain = path
            .bytes()
            .all(|byte| byte.is_ascii_graphic() && byte != b'#');
        if !path.starts_with('/') || path.starts_with("//") || !plain || path.len() > MAX_PATH {
            return Err("检查地址要以 / 开头，并且只含英文、数字和常用符号，例如 /health。".into());
        }
        if !(100..=599).contains(status) {
            return Err("期望的状态码需要在 100 到 599 之间。".into());
        }
        if json_equals.len() > MAX_FIELDS {
            return Err(format!("最多核对 {MAX_FIELDS} 个字段。"));
        }
        if json_equals
            .values()
            .any(|value| value.is_array() || value.is_object())
        {
            return Err("只能核对文字、数字、真假值和空值。".into());
        }
        if !(1_000..=MAX_TIMEOUT_MS).contains(timeout_ms) {
            return Err(format!(
                "等待时间需要在 1 到 {} 秒之间。",
                MAX_TIMEOUT_MS / 1_000
            ));
        }
        Ok(())
    }

    pub fn path(&self) -> &str {
        let Self::Http { path, .. } = self;
        path
    }

    /// 判断是否需要读取响应正文。
    pub fn needs_body(&self) -> bool {
        let Self::Http { json_equals, .. } = self;
        !json_equals.is_empty()
    }

    pub fn timeout_ms(&self) -> u64 {
        let Self::Http { timeout_ms, .. } = self;
        *timeout_ms
    }

    /// 核对一次响应。不符合时说明差在哪里。
    pub fn judge(&self, status: u16, body: &[u8]) -> Result<(), String> {
        let Self::Http {
            status: wanted,
            json_equals,
            ..
        } = self;
        if status != *wanted {
            return Err(format!("返回 {status}，期望 {wanted}。"));
        }
        if json_equals.is_empty() {
            return Ok(());
        }
        let Ok(Value::Object(fields)) = serde_json::from_slice(body) else {
            return Err("响应不是 JSON 对象。".into());
        };
        for (name, wanted) in json_equals {
            match fields.get(name) {
                Some(found) if found == wanted => {}
                Some(_) => return Err(format!("响应中的 {name} 与期望不同。")),
                None => return Err(format!("响应中没有 {name}。")),
            }
        }
        Ok(())
    }
}

pub fn check_name(name: &str) -> Result<(), String> {
    let count = name.chars().count();
    if name.trim() != name || count == 0 || count > MAX_NAME || name.contains(char::is_control) {
        return Err(format!("任务名称需要 1 到 {MAX_NAME} 个字。"));
    }
    Ok(())
}

pub fn check_tool_name(name: &str) -> Result<(), String> {
    let plain = name
        .chars()
        .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | '+'));
    if name.is_empty() || name.starts_with('.') || name.len() > 64 || !plain {
        return Err("工具名称只能使用字母、数字和 - _ . +，例如 go。".into());
    }
    Ok(())
}

/// 相对位置统一使用 `/`，不允许离开任务目录。是否经由链接离开要到使用时再查。
fn check_relative(path: &str, what: &str) -> Result<(), String> {
    let odd =
        |c: char| matches!(c, '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control();
    let plain = path
        .split('/')
        .all(|part| !part.is_empty() && part != "." && part != "..");
    if !plain || path.contains(odd) || path.chars().count() > MAX_PATH {
        return Err(format!(
            "{what}需要是任务目录里的相对位置，用 / 分隔，例如 bin/harbor.exe。"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 设计稿里的演示服务。
    fn harbor() -> TaskSpec {
        let design = include_str!("../../../docs/design.md").replace("\r\n", "\n");
        let (_, rest) = design.split_once("```json\n").unwrap();
        let (example, _) = rest.split_once("```").unwrap();
        serde_json::from_str(example).unwrap()
    }

    fn refused(change: impl FnOnce(&mut TaskSpec)) -> String {
        let mut spec = harbor();
        change(&mut spec);
        spec.check().unwrap_err()
    }

    #[test]
    fn the_documented_template_is_accepted_and_kept_as_written() {
        let spec = harbor();
        assert_eq!(spec.check(), Ok(()));
        assert!(spec.maps_port());
        assert_eq!(
            spec.arguments(Some(8081)),
            ["demo", "-fast", "-listen", "127.0.0.1:8081"]
        );
        let written = serde_json::to_value(&spec).unwrap();
        assert_eq!(written["program"]["origin"], "worktree");
        assert_eq!(written["ready"]["jsonEquals"]["status"], "ok");
        assert_eq!(serde_json::from_value::<TaskSpec>(written).unwrap(), spec);
    }

    #[test]
    fn unknown_fields_are_not_silently_dropped() {
        let mut value = serde_json::to_value(harbor()).unwrap();
        value["shell"] = "cmd /c start".into();
        assert!(serde_json::from_value::<TaskSpec>(value).is_err());
        let mut value = serde_json::to_value(harbor()).unwrap();
        value["ready"]["host"] = "example.com".into();
        assert!(serde_json::from_value::<TaskSpec>(value).is_err());
    }

    #[test]
    fn stored_content_is_either_usable_or_explained() {
        let stored = serde_json::to_string(&harbor()).unwrap();
        assert_eq!(TaskSpec::read(&stored), Ok(harbor()));
        let mut later = harbor();
        later.v = 2;
        let mut unsafe_place = harbor();
        unsafe_place.cwd = "../elsewhere".into();
        let written = |spec: &TaskSpec| serde_json::to_string(spec).unwrap();
        for (stored, hint) in [
            ("{}".to_owned(), "任务格式"),
            (r#"{"command":"go test"}"#.to_owned(), "任务格式"),
            // 以后的版本即使字段都认识，含义也可能不同。
            (written(&later), "版本：2"),
            (r#"{"v":3,"steps":[]}"#.to_owned(), "版本：3"),
            (written(&unsafe_place), "工作目录"),
        ] {
            let broken = TaskSpec::read(&stored).unwrap_err();
            assert!(broken.reason.contains(hint), "{broken:?}");
            assert_eq!(broken.stored, stored);
        }
    }

    #[test]
    fn programs_and_directories_stay_inside_the_task_directory() {
        for path in [
            "",
            "/bin/sh",
            "../a.exe",
            "a/../../b",
            "C:/a.exe",
            r"bin\a.exe",
            "a//b",
            "./a",
        ] {
            refused(|spec| spec.program = Program::Worktree { path: path.into() });
            refused(|spec| spec.cwd = path.into());
        }
        for name in ["", "../go", "C:go", "go build", ".hidden"] {
            refused(|spec| spec.program = Program::Tool { name: name.into() });
        }
    }

    #[test]
    fn the_port_is_one_typed_integer() {
        assert!(refused(|spec| spec.port = None).contains("端口"));
        refused(|spec| spec.port = Some(0));
        refused(|spec| {
            spec.port = None;
            spec.args.clear();
        });
        refused(|spec| spec.kind = TaskKind::Once);

        let mut fixed = harbor();
        fixed.args = vec!["-listen".into(), "127.0.0.1:8080".into()];
        assert_eq!(fixed.check(), Ok(()));
        assert!(!fixed.maps_port());
        assert_eq!(fixed.arguments(Some(9000)), fixed.args);
    }

    #[test]
    fn readiness_only_reaches_a_path_on_this_task() {
        for path in [
            "health",
            "//example.com/",
            "http://a/",
            "/a b",
            "/检查",
            "/a\r\nX: 1",
            "/a#b",
        ] {
            refused(|spec| {
                let Some(Ready::Http { path: target, .. }) = &mut spec.ready else {
                    unreachable!()
                };
                *target = path.into();
            });
        }
    }

    #[test]
    fn a_response_must_match_every_condition() {
        let ready = harbor().ready.unwrap();
        let ok = br#"{"service":"HarborAPI","status":"ok","extra":1}"#;
        assert_eq!(ready.judge(200, ok), Ok(()));
        assert!(ready.judge(503, ok).unwrap_err().contains("503"));
        assert!(ready.judge(200, b"<html>").is_err());
        assert!(ready.judge(200, br#"{"service":"HarborAPI"}"#).is_err());
        let other = br#"{"service":"Other","status":"ok"}"#;
        assert!(ready.judge(200, other).unwrap_err().contains("service"));
    }

    #[test]
    fn the_shown_command_keeps_arguments_apart() {
        let program = Program::Worktree {
            path: "bin/my tool".into(),
        };
        let args = ["-m", "两 个词", "", "a\"b"].map(String::from);
        let spec = TaskSpec::new(TaskKind::Once, program, args.into());
        let shown = spec.command_line(None);
        let (_, rest) = shown.split_once("my tool").unwrap();
        assert_eq!(rest, r#"" -m "两 个词" "" "a\"b""#);
        assert!(harbor().command_line(Some(8081)).ends_with(":8081"));
    }

    #[test]
    fn names_are_short_and_visible() {
        assert_eq!(check_name("启动演示"), Ok(()));
        for name in ["", " ", " a", "a\nb", &"长".repeat(MAX_NAME + 1)] {
            assert!(check_name(name).is_err(), "{name:?}");
        }
    }
}
