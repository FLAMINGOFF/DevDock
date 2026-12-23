//! 虚构样例工作区。
//!
//! 样例写在 DevDock 自己的目录里，使用独立的数据文件，与真实项目互不相干。提交由系统 Git
//! 现场生成，资料目录名取自真实的提交编号，不照抄设计稿里的短号。
//!
//! 样例里的服务是随 DevDock 一起构建的 `harbor-demo`，它只监听本机地址，不读写文件。

mod history;

use std::ffi::OsStr;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

use crate::App;
use crate::adapters::programs;
use crate::app::TaskDraft;
use crate::domain::ids::ProjectId;
use crate::domain::oid::Oid;
use crate::domain::task::{Program, Ready, TaskKind, TaskSpec};
use crate::error::{AppError, AppResult, ErrorCode};

pub const HARBOR: &str = "HarborAPI";
const MAP_GARDEN: &str = "MapGarden";
const FIELD_NOTES: &str = "FieldNotes";
const NOTICE: &str = "样例说明.txt";
/// 最先写入、从不删除，用来认出由 DevDock 建立的样例目录。
const OWNED: &str = ".devdock-sample";

/// 演示服务在样例仓库里的位置，相当于它的构建结果。`.gitignore` 已经排除这个目录。
const SERVICE: &str = "bin/harbor.exe";

/// 没有任何内容的合法 ZIP 文件。
const EMPTY_ZIP: [u8; 22] = [
    b'P', b'K', 5, 6, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
];

/// 腾空存放样例的目录，以便重新生成。目录里有不是 DevDock 建立的内容时保持原样并报告。
pub fn clear(dir: &Path) -> AppResult<()> {
    std::fs::create_dir_all(dir)?;
    let entries = std::fs::read_dir(dir)?.collect::<Result<Vec<_>, _>>()?;
    let mark = dir.join(OWNED);
    if !entries.is_empty() && !mark.is_file() {
        let dir = dir.display();
        return Err(AppError::invalid(format!(
            "{dir} 里有不是样例的内容，没有改动它。请先移走，再生成样例。"
        )));
    }
    std::fs::write(&mark, "")?;
    for entry in entries {
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            std::fs::remove_dir_all(path)?;
        } else if path != mark {
            std::fs::remove_file(path)?;
        }
    }
    Ok(())
}

/// 与 DevDock 放在同一目录的演示服务。从源码运行时可能还没有构建。
pub fn service_program() -> Option<PathBuf> {
    let own = std::env::current_exe().ok()?;
    let program = own.with_file_name(programs::file_name("harbor-demo"));
    program.is_file().then_some(program)
}

/// 在 `workspace` 生成样例。目录必须不存在或为空，避免覆盖任何已有内容。
///
/// 没有给出演示服务时，样例里的任务会提示先构建。
pub fn generate(git: &Path, service: Option<&Path>, workspace: &Path) -> AppResult<()> {
    std::fs::create_dir_all(workspace)?;
    if std::fs::read_dir(workspace)?.next().is_some() {
        return Err(AppError::invalid("样例目录不是空的，没有写入任何内容。"));
    }
    std::fs::write(
        workspace.join(NOTICE),
        "本目录由 DevDock 生成，项目、提交和报告全部虚构，可以随时删除或重新生成。\n",
    )?;

    let repo = SampleRepo::create(git, workspace.join(HARBOR))?;
    let commits = repo.import(&history::stream())?;
    let [second, third, fourth, _, head] = commits.as_slice() else {
        return Err(AppError::new(ErrorCode::Internal, "样例提交数量不符。"));
    };
    let absent = repo.absent_prefix(head)?;
    if let Some(service) = service {
        let copy = repo.dir.join(SERVICE);
        std::fs::create_dir_all(copy.parent().expect("位于子目录里"))?;
        std::fs::copy(service, copy)?;
    }
    let rounds = [
        ("review6", short(head), "第六轮验收报告", true),
        ("review", short(head), "第五轮验收报告", true),
        ("review", short(fourth), "第四轮验收报告", false),
        ("review", short(third), "第三轮验收报告", false),
        ("review", short(second), "第二轮验收报告", false),
        ("review", absent.as_str(), "验收报告", false),
    ];
    for (label, short, title, with_steps) in rounds {
        let dir = workspace.join(format!("{HARBOR}-{label}-{short}"));
        write(
            &dir,
            &format!("{title}.md"),
            &format!(
                "# {title}（虚构样例）\n\n- 项目：{HARBOR}\n- 目录标注的提交：{short}\n\
                 - 健康检查：通过\n- 重启后数据保留：通过\n- 端口冲突提示：通过\n"
            ),
        )?;
        write(
            &dir,
            "results.txt",
            "ok   harbor/internal/health   0.41s\nok   harbor/internal/manager  1.08s\n",
        )?;
        if with_steps {
            write(
                &dir,
                "验收步骤.md",
                "1. 构建演示程序\n2. 启动并等待健康检查\n3. 重启后再次核对\n",
            )?;
        }
        std::fs::write(dir.join(format!("{HARBOR}-{short}-{label}.zip")), EMPTY_ZIP)?;
    }

    let garden = workspace.join(MAP_GARDEN);
    write(
        &garden,
        "MapGarden.html",
        "<!doctype html>\n<title>MapGarden</title>\n<h1>虚构的静态网页</h1>\n",
    )?;
    write(
        &garden,
        "README.md",
        "# MapGarden\n\n虚构的本地网页项目，没有使用 Git。\n",
    )?;
    write(
        &garden,
        "build.cjs",
        "console.log('虚构样例，不需要构建')\n",
    )?;
    let notes = workspace.join(FIELD_NOTES).join("output");
    write(
        &notes,
        "FieldNotes_Design_v0.2_zh-CN.md",
        "# FieldNotes 设计稿 v0.2\n",
    )?;
    write(
        &notes,
        "FieldNotes_Design_zh-CN.md",
        "# FieldNotes 设计稿\n",
    )?;
    std::fs::create_dir_all(notes.join("pdf"))?;
    Ok(())
}

/// 把生成好的样例登记到应用。样例仓库由 DevDock 创建，因此直接许可只读查询。
///
/// 只认样例工作区里的那一个目录。数据文件可能是复用的，里面也许有同名的真实项目，它的许可由
/// 用户决定。
pub async fn register(app: &App, workspace: &Path) -> AppResult<()> {
    let root = app.add_root(workspace).await?;
    app.scan_root(&root.id, Arc::new(|_| {})).await?;
    let harbor = root.key.child(HARBOR);
    let project = app
        .projects()
        .await?
        .into_iter()
        .find(|project| project.key == harbor)
        .ok_or_else(|| AppError::not_found("样例项目"))?;
    let outcome = app.set_git_access(&project.id, true).await?;
    if let Some(issue) = outcome.issue {
        return Err(issue);
    }
    add_tasks(app, outcome.project_id).await?;
    for folder in [MAP_GARDEN, FIELD_NOTES] {
        app.register_folder(&root.id, folder).await?;
    }
    Ok(())
}

/// 两个服务使用同一个端口，先后启动就能看到端口冲突。
async fn add_tasks(app: &App, project_id: ProjectId) -> AppResult<()> {
    let run = |kind, args: &[&str]| {
        let program = Program::Worktree {
            path: SERVICE.into(),
        };
        TaskSpec::new(kind, program, args.iter().map(|&arg| arg.into()).collect())
    };
    let service = |args| TaskSpec {
        port: Some(8080),
        ready: Some(Ready::Http {
            path: "/health".into(),
            status: 200,
            json_equals: [("service", HARBOR), ("status", "ok")]
                .map(|(field, value)| (field.into(), value.into()))
                .into(),
            timeout_ms: 15_000,
        }),
        ..run(TaskKind::Service, args)
    };
    let listen = "127.0.0.1:{port}";
    let tasks = [
        ("演示服务", service(&["demo", "-fast", "-listen", listen])),
        (
            "演示服务（启动较慢）",
            service(&["demo", "-listen", listen]),
        ),
        ("运行测试", run(TaskKind::Once, &["test"])),
    ];
    let worktree_id = app
        .worktrees(&project_id)
        .await?
        .first()
        .map(|tree| tree.id.clone());
    for (name, spec) in tasks {
        app.save_task(TaskDraft {
            seen: None,
            project_id: project_id.clone(),
            worktree_id: worktree_id.clone(),
            name: name.into(),
            spec,
        })
        .await?;
    }
    Ok(())
}

fn short(oid: &Oid) -> &str {
    &oid.as_str()[..7]
}

fn write(dir: &Path, name: &str, text: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join(name), text)
}

/// 样例仓库的写入操作。真实项目只经过只读的 `GitReader`，不会用到这里。
struct SampleRepo {
    git: PathBuf,
    dir: PathBuf,
}

impl SampleRepo {
    fn create(git: &Path, dir: PathBuf) -> AppResult<Self> {
        std::fs::create_dir_all(&dir)?;
        let repo = Self {
            git: git.to_path_buf(),
            dir,
        };
        // 不使用用户模板，免得把钩子带进来。
        repo.run(
            &["init", "--quiet", "--initial-branch=main", "--template="],
            b"",
        )?;
        repo.run(&["config", "core.autocrlf", "false"], b"")?;
        Ok(repo)
    }

    /// 导入全部历史并检出，返回从旧到新的提交编号。
    fn import(&self, stream: &[u8]) -> AppResult<Vec<Oid>> {
        self.run(&["fast-import", "--quiet"], stream)?;
        self.run(&["reset", "--quiet", "--hard"], b"")?;
        let listed = self.run(&["rev-list", "--reverse", "HEAD"], b"")?;
        listed
            .lines()
            .map(|line| {
                Oid::parse(line)
                    .ok_or_else(|| AppError::new(ErrorCode::Internal, "样例提交编号无效。"))
            })
            .collect()
    }

    /// 选一个仓库里不存在的短号，演示「本地无法解析」。
    fn absent_prefix(&self, head: &Oid) -> AppResult<String> {
        let reversed: String = head.as_str().chars().rev().collect();
        for start in 0..=reversed.len() - 7 {
            let hex = &reversed[start..start + 7];
            let mixed = hex.bytes().any(|b| b.is_ascii_digit())
                && hex.bytes().any(|b| b.is_ascii_alphabetic());
            if mixed
                && self
                    .run(&["rev-parse", &format!("--disambiguate={hex}")], b"")?
                    .is_empty()
            {
                return Ok(hex.to_owned());
            }
        }
        Err(AppError::new(
            ErrorCode::Internal,
            "没有找到可用的样例短号。",
        ))
    }

    fn run<S: AsRef<OsStr>>(&self, args: &[S], input: &[u8]) -> AppResult<String> {
        let mut command = Command::new(&self.git);
        for (name, _) in std::env::vars_os() {
            if name
                .to_string_lossy()
                .to_ascii_uppercase()
                .starts_with("GIT_")
            {
                command.env_remove(name);
            }
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        let mut child = command
            .current_dir(&self.dir)
            // 用户的全局设置不应影响样例内容。
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env(
                "GIT_CONFIG_GLOBAL",
                if cfg!(windows) { "NUL" } else { "/dev/null" },
            )
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        // 先写完再读。各命令在读完输入前几乎没有输出，不会互相等待。
        child.stdin.take().expect("已设置管道").write_all(input)?;
        let output = child.wait_with_output()?;
        if output.status.success() {
            return Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned());
        }
        Err(AppError::new(
            ErrorCode::GitFailed,
            format!(
                "生成样例失败：{}",
                String::from_utf8_lossy(&output.stderr).trim()
            ),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_folders_created_by_devdock_are_emptied() {
        let temp = tempfile::tempdir().unwrap();
        let sample = temp.path().join("sample");
        clear(&sample).unwrap();
        write(&sample.join("workspace"), "生成到一半.txt", "").unwrap();
        clear(&sample).unwrap();
        assert!(!sample.join("workspace").exists());

        let own = temp.path().join("own");
        write(&own, "重要.txt", "用户自己的文件").unwrap();
        assert_eq!(clear(&own).unwrap_err().code, ErrorCode::InvalidInput);
        assert_eq!(std::fs::read_dir(&own).unwrap().count(), 1);
    }
}
