//! 通过系统 Git 命令行实现只读查询。
//!
//! 参数一律用数组传递并固定工作目录。每次查询都会清掉继承的 `GIT_*` 环境变量，关闭钩子、
//! fsmonitor 和交互提示，并禁止一切传输协议，因此查询不会联网，也不会改写索引。

use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use async_trait::async_trait;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;
use tokio::sync::{OnceCell, Semaphore};

use super::{
    CommitInfo, FileChange, GitError, GitReader, GitResult, GitVersion, ListedWorktree, LocalSide,
    RepoIdentity, WorktreeStatus, parse,
};
use crate::adapters::programs;
use crate::domain::oid::{HexPrefix, ObjectKind, Oid};

/// `worktree list -z` 从这个版本开始提供。
const MIN_VERSION: GitVersion = GitVersion {
    major: 2,
    minor: 36,
    patch: 0,
};
const LOG_FORMAT: &str = "--format=%H%x00%h%x00%ct%x00%s";
const NULL_DEVICE: &str = if cfg!(windows) { "NUL" } else { "/dev/null" };

#[derive(Debug, Clone)]
pub struct GitLimits {
    pub timeout: Duration,
    pub output_bytes: usize,
    /// 逐个列出未跟踪文件时的上限，大约五万个。超过之后只列目录。
    pub untracked_bytes: usize,
    pub concurrency: usize,
}

impl Default for GitLimits {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(20),
            output_bytes: 32 * 1024 * 1024,
            untracked_bytes: 4 * 1024 * 1024,
            concurrency: 2,
        }
    }
}

pub struct GitCli {
    program: Option<PathBuf>,
    limits: GitLimits,
    slots: Semaphore,
    version: OnceCell<GitVersion>,
}

impl GitCli {
    /// 在 PATH 和常见安装位置寻找 Git。
    pub fn detect() -> Self {
        Self::with_program(find_git(), GitLimits::default())
    }

    /// 使用用户指定的 Git。
    pub fn at(program: PathBuf) -> Self {
        Self::with_program(Some(program), GitLimits::default())
    }

    /// `program` 为空表示系统没有 Git，此时所有查询返回 [`GitError::Missing`]。
    pub fn with_program(program: Option<PathBuf>, limits: GitLimits) -> Self {
        Self {
            program,
            slots: Semaphore::new(limits.concurrency),
            limits,
            version: OnceCell::new(),
        }
    }

    async fn query<S: AsRef<OsStr>>(&self, dir: &Path, args: &[S]) -> GitResult<Vec<u8>> {
        self.query_with_input(dir, args, None).await
    }

    async fn query_with_input<S: AsRef<OsStr>>(
        &self,
        dir: &Path,
        args: &[S],
        input: Option<Vec<u8>>,
    ) -> GitResult<Vec<u8>> {
        self.version().await?;
        let limit = self.limits.output_bytes;
        self.run(Some(dir), args, input, limit).await
    }

    /// `untracked` 决定未跟踪的内容逐个文件列出，还是只列目录。
    async fn query_status(&self, dir: &Path, untracked: &str, limit: usize) -> GitResult<Vec<u8>> {
        self.version().await?;
        let untracked = format!("--untracked-files={untracked}");
        let args = [
            "--no-optional-locks",
            "status",
            "--porcelain=v2",
            "--branch",
            "--no-ahead-behind",
            &untracked,
            "--ignore-submodules=none",
            "--find-renames",
            "-z",
        ];
        self.run(Some(dir), &args, None, limit).await
    }

    async fn run<S: AsRef<OsStr>>(
        &self,
        dir: Option<&Path>,
        args: &[S],
        input: Option<Vec<u8>>,
        limit: usize,
    ) -> GitResult<Vec<u8>> {
        let program = self.program.as_ref().ok_or(GitError::Missing)?;
        let _slot = self.slots.acquire().await.map_err(|_| GitError::Timeout)?;

        let mut command = Command::new(program);
        isolate(&mut command, dir);
        command
            .args(args)
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let mut child = command.spawn().map_err(|error| match (error.kind(), dir) {
            (io::ErrorKind::NotFound, Some(dir)) if !dir.is_dir() => {
                GitError::MissingDirectory(dir.to_path_buf())
            }
            (io::ErrorKind::NotFound, _) => GitError::Missing,
            _ => GitError::Failed(error.to_string()),
        })?;

        let mut stdin = child.stdin.take();
        let stdout = child.stdout.take().expect("已设置管道");
        let stderr = child.stderr.take().expect("已设置管道");
        let work = async {
            let feed = async {
                if let (Some(pipe), Some(bytes)) = (stdin.as_mut(), input.as_ref()) {
                    // Git 提前退出时管道会断开，真正的原因在退出码和错误输出里。
                    let _ = pipe.write_all(bytes).await;
                }
                drop(stdin.take());
                Ok(())
            };
            let ((), output, errors) = tokio::try_join!(
                feed,
                read_capped(stdout, limit),
                read_head(stderr, 16 * 1024),
            )?;
            let status = child
                .wait()
                .await
                .map_err(|error| GitError::Failed(error.to_string()))?;
            if status.success() {
                Ok(output)
            } else {
                Err(classify(&String::from_utf8_lossy(&errors)))
            }
        };
        // 超时后 child 被丢弃，kill_on_drop 会结束 Git 进程。
        tokio::time::timeout(self.limits.timeout, work)
            .await
            .unwrap_or(Err(GitError::Timeout))
    }
}

/// 固定环境与配置。命令行上的 `-c` 优先于仓库自身配置，也会传给子模块查询。
fn isolate(command: &mut Command, dir: Option<&Path>) {
    for (name, _) in std::env::vars_os() {
        if name
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("GIT_")
        {
            command.env_remove(name);
        }
    }
    command
        .env("LC_ALL", "C")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        // 部分克隆缺对象时不按需下载。旧版 Git 不认识前一个变量，靠后一个拒绝所有协议。
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_ALLOW_PROTOCOL", "none")
        .args(["--no-pager", "-c", "core.fsmonitor=false"])
        .args(["-c", &format!("core.hooksPath={NULL_DEVICE}")])
        // 默认情况下 git diff 会顺手刷新索引，--no-optional-locks 管不到它。
        .args(["-c", "diff.autoRefreshIndex=false"]);
    if let Some(dir) = dir {
        command.current_dir(dir);
        if let Some(parent) = dir.parent() {
            // 目录里的 .git 无效时，不要向上找到别的仓库。
            command.env("GIT_CEILING_DIRECTORIES", parent);
        }
    }
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
}

async fn read_capped(mut pipe: impl AsyncRead + Unpin, limit: usize) -> GitResult<Vec<u8>> {
    let mut bytes = Vec::new();
    (&mut pipe)
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .await
        .map_err(|error| GitError::Failed(error.to_string()))?;
    if bytes.len() > limit {
        return Err(GitError::TooLarge);
    }
    Ok(bytes)
}

/// 只保留开头，但会读完整个流，避免 Git 因管道写满而卡住。
async fn read_head(mut pipe: impl AsyncRead + Unpin, keep: usize) -> GitResult<Vec<u8>> {
    let mut head = Vec::new();
    let mut chunk = [0; 4096];
    loop {
        match pipe.read(&mut chunk).await {
            Ok(0) => return Ok(head),
            Ok(count) => {
                let room = keep.saturating_sub(head.len());
                head.extend_from_slice(&chunk[..count.min(room)]);
            }
            Err(error) => return Err(GitError::Failed(error.to_string())),
        }
    }
}

fn classify(errors: &str) -> GitError {
    if errors.contains("detected dubious ownership") {
        GitError::Untrusted
    } else if errors.contains("not a git repository") {
        GitError::NotARepository
    } else {
        let line = errors.lines().find(|line| !line.trim().is_empty());
        GitError::Failed(line.unwrap_or("没有错误说明").chars().take(300).collect())
    }
}

fn find_git() -> Option<PathBuf> {
    let installed = [
        ("ProgramFiles", r"Git\cmd\git.exe"),
        ("LocalAppData", r"Programs\Git\cmd\git.exe"),
        ("ProgramFiles(x86)", r"Git\cmd\git.exe"),
    ];
    programs::on_path("git").or_else(|| {
        installed
            .into_iter()
            .filter(|_| cfg!(windows))
            .filter_map(|(variable, rest)| {
                Some(PathBuf::from(std::env::var_os(variable)?).join(rest))
            })
            .find(|candidate| candidate.is_file())
    })
}

#[async_trait]
impl GitReader for GitCli {
    fn program(&self) -> Option<&Path> {
        self.program.as_deref()
    }

    async fn version(&self) -> GitResult<GitVersion> {
        let found = *self
            .version
            .get_or_try_init(|| async {
                let limit = self.limits.output_bytes;
                parse::version(&self.run(None, &["version"], None, limit).await?)
            })
            .await?;
        if found < MIN_VERSION {
            return Err(GitError::Unsupported {
                found,
                needed: MIN_VERSION,
            });
        }
        Ok(found)
    }

    async fn identify(&self, dir: &Path) -> GitResult<RepoIdentity> {
        let output = self
            .query(
                dir,
                &[
                    "rev-parse",
                    "--path-format=absolute",
                    "--is-inside-work-tree",
                    "--git-common-dir",
                ],
            )
            .await?;
        let text = String::from_utf8_lossy(&output);
        let (inside, common) = text
            .split_once('\n')
            .ok_or(GitError::Unexpected("仓库位置"))?;
        let top_level = if inside.trim() == "true" {
            let output = self
                .query(
                    dir,
                    &["rev-parse", "--path-format=absolute", "--show-toplevel"],
                )
                .await?;
            Some(line_path(&output))
        } else {
            None
        };
        Ok(RepoIdentity {
            common_dir: line_path(common.as_bytes()),
            top_level,
        })
    }

    async fn worktrees(&self, dir: &Path) -> GitResult<Vec<ListedWorktree>> {
        let output = self
            .query(dir, &["worktree", "list", "--porcelain", "-z"])
            .await?;
        parse::worktrees(&output)
    }

    async fn status(&self, dir: &Path) -> GitResult<WorktreeStatus> {
        let listed = self.query_status(dir, "all", self.limits.untracked_bytes);
        let output = match listed.await {
            // 忘了忽略的依赖或构建目录里可能有几十万个文件。只列目录仍然能看到其余的改动。
            Err(GitError::TooLarge | GitError::Timeout) => {
                self.query_status(dir, "normal", self.limits.output_bytes)
                    .await?
            }
            listed => listed?,
        };
        parse::status(&output)
    }

    async fn head(&self, dir: &Path) -> GitResult<Option<Oid>> {
        // 空仓库的 HEAD 无法解析，此时没有输出，也不算失败。
        let output = self
            .query(dir, &["rev-parse", "--revs-only", "HEAD"])
            .await?;
        let text = String::from_utf8_lossy(&output);
        match text.trim() {
            "" => Ok(None),
            oid => Oid::parse(oid)
                .map(Some)
                .ok_or(GitError::Unexpected("当前提交")),
        }
    }

    async fn objects_with_prefix(
        &self,
        dir: &Path,
        prefix: &HexPrefix,
    ) -> GitResult<Vec<(Oid, ObjectKind)>> {
        let ids = self
            .query(
                dir,
                &["rev-parse", &format!("--disambiguate={}", prefix.as_str())],
            )
            .await?;
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let output = self
            .query_with_input(
                dir,
                &["cat-file", "--batch-check=%(objectname) %(objecttype)"],
                Some(ids),
            )
            .await?;
        parse::objects(&output)
    }

    async fn commits(&self, dir: &Path, oids: &[Oid]) -> GitResult<Vec<CommitInfo>> {
        let mut found = Vec::new();
        // Windows 命令行有长度上限，分批查询。
        for batch in oids.chunks(100) {
            let mut args = log_args();
            args.extend(["--no-walk=unsorted".into(), "--ignore-missing".into()]);
            args.extend(batch.iter().map(|oid| oid.as_str().into()));
            args.push("--".into());
            let batch_found = parse::commits(&self.query(dir, &args).await?)?;
            found.extend(
                batch_found
                    .into_iter()
                    .filter(|commit| batch.contains(&commit.oid)),
            );
        }
        Ok(found)
    }

    async fn history(&self, dir: &Path, from: &Oid, limit: usize) -> GitResult<Vec<CommitInfo>> {
        let mut args = log_args();
        args.extend([
            format!("--max-count={limit}").into(),
            from.as_str().into(),
            "--".into(),
        ]);
        parse::commits(&self.query(dir, &args).await?)
    }

    async fn diff_commits(&self, dir: &Path, from: &Oid, to: &Oid) -> GitResult<Vec<FileChange>> {
        let mut args = diff_args();
        args.extend([from.as_str(), to.as_str(), "--"]);
        parse::numstat(&self.query(dir, &args).await?)
    }

    async fn diff_local(&self, dir: &Path, side: LocalSide) -> GitResult<Vec<FileChange>> {
        let mut args = diff_args();
        if side == LocalSide::Staged {
            args.push("--cached");
        }
        args.push("--");
        parse::numstat(&self.query(dir, &args).await?)
    }

    async fn divergence(&self, dir: &Path, from: &Oid, to: &Oid) -> GitResult<(u64, u64)> {
        let output = self
            .query(
                dir,
                &[
                    "rev-list",
                    "--left-right",
                    "--count",
                    &format!("{from}...{to}"),
                    "--",
                ],
            )
            .await?;
        let text = String::from_utf8_lossy(&output);
        let mut counts = text.split_whitespace().map(str::parse);
        match (counts.next(), counts.next()) {
            (Some(Ok(left)), Some(Ok(right))) => Ok((left, right)),
            _ => Err(GitError::Unexpected("提交数量")),
        }
    }
}

/// 明确写出会受用户配置影响的选项，让不同机器得到同样的统计。
fn diff_args() -> Vec<&'static str> {
    vec![
        "diff",
        "--no-ext-diff",
        "--no-textconv",
        "--no-relative",
        "--ignore-submodules=none",
        "--find-renames",
        "--numstat",
        "-z",
    ]
}

fn log_args() -> Vec<OsString> {
    [
        "log",
        "-z",
        "--no-show-signature",
        "--no-decorate",
        "--no-color",
        "--abbrev=7",
        LOG_FORMAT,
    ]
    .map(OsString::from)
    .to_vec()
}

fn line_path(output: &[u8]) -> PathBuf {
    let text = String::from_utf8_lossy(output);
    parse::native_path(text.trim_end_matches(['\r', '\n']))
}
