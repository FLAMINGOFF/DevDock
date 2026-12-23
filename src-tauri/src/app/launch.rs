//! 从预览到启动。
//!
//! 预览会把模板解析成确切的程序、目录和参数，并给出一个只能用一次的凭据。启动时重新解析一遍，
//! 与预览时有任何不同都要求重新核对。凭据只放在内存里。

use std::collections::HashMap;
use std::io;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::Arc;

use serde::Serialize;
use tokio::net::TcpSocket;
use ts_rs::TS;

use super::access::verify_in_roots;
use super::open::{file_in, within};
use super::run::{RunView, Runs};
use super::{App, blocking};
use crate::adapters::process::{Launch, LaunchError};
use crate::adapters::programs::{self, FileStamp};
use crate::adapters::sqlite::{NewRun, StoreError};
use crate::domain::ids::{PlanId, RunId, TaskId};
use crate::domain::location::PathKey;
use crate::domain::run::{Outcome, RunEnd};
use crate::domain::task::{Program, Ready, Task, TaskKind, TaskSpec};
use crate::error::{AppError, AppResult, ErrorCode};

/// 预览在这段时间内有效。
const PLAN_LIFETIME_MS: i64 = 5 * 60 * 1000;
/// 从占用的端口往后找这么多个。
const PORTS_TO_TRY: u16 = 50;

/// 启动之前给用户核对的全部内容。
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RunPreview {
    /// 启动凭据。暂时不能启动时为空，原因见 `blocker`。
    pub plan_id: Option<PlanId>,
    pub blocker: Option<Blocker>,
    pub task_id: TaskId,
    pub name: String,
    pub revision: u32,
    pub kind: TaskKind,
    /// 任务绑定的目录。
    pub directory: String,
    /// 程序启动时所在的目录。
    pub cwd: String,
    pub program: Option<ProgramFile>,
    pub args: Vec<String>,
    pub command: String,
    /// 程序会得到的环境变量，只列名称。
    pub environment: Vec<String>,
    pub port: Option<PortPlan>,
    pub ready: Option<Ready>,
    /// 这次打开 DevDock 以来，已经用同样的内容启动过。
    pub familiar: bool,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ProgramFile {
    pub path: String,
    /// 文件的修改时间。它不一定由当前版本的代码构建而来。
    pub modified_ms: Option<i64>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PortPlan {
    pub number: u16,
    /// 参数里写明了端口的位置，可以只为这一次换一个。
    pub adjustable: bool,
}

/// 暂时不能启动的原因。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Blocker {
    Running {
        run_id: RunId,
    },
    /// 任务目录里没有这个程序，通常是还没有构建。
    NotBuilt {
        path: String,
    },
    /// 还没有在这台电脑上确认过工具的位置。
    UnknownTool {
        name: String,
        /// 在 PATH 里找到的程序。
        found: Option<String>,
    },
    PortBusy {
        port: u16,
        occupant: Occupant,
        /// 可以改用的空闲端口。
        suggestion: Option<u16>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "by", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Occupant {
    /// DevDock 里的另一个任务。
    Task { name: String },
    /// 其他程序。系统没有说明时名称为空。
    Program { name: Option<String> },
    /// 系统保留了这个端口，普通程序不能使用。
    System,
}

#[derive(Default)]
pub(super) struct Plans {
    pending: HashMap<PlanId, Plan>,
    /// 用户在这次打开 DevDock 期间确认并启动过的内容。
    confirmed: HashMap<TaskId, Resolved>,
}

struct Plan {
    /// 发起预览的窗口。
    holder: String,
    made_ms: i64,
    task_id: TaskId,
    resolved: Resolved,
    /// 已经用来启动的运行。重复点击时返回它。
    used: Option<RunId>,
}

/// 模板在此刻对应的确切内容。
#[derive(Debug, Clone, PartialEq, Eq)]
struct Resolved {
    revision: u32,
    /// 任务绑定的目录。
    place: PathKey,
    cwd: PathBuf,
    program: PathBuf,
    stamp: FileStamp,
    args: Vec<String>,
    port: Option<u16>,
}

impl Resolved {
    /// 除了程序文件本身有没有更新，其余都相同。
    fn same_request(&self, other: &Self) -> bool {
        let without_stamp = |it: &Self| {
            let mut it = it.clone();
            it.stamp = FileStamp::default();
            it
        };
        without_stamp(self) == without_stamp(other)
    }
}

impl App {
    /// 解析任务并生成预览。`port` 只对这一次有效。
    pub async fn prepare_run(
        &self,
        holder: &str,
        task: &TaskId,
        port: Option<u16>,
    ) -> AppResult<RunPreview> {
        let task = self.store.task(task).await?;
        let spec = usable(&task)?;
        let port = requested_port(spec, port)?;
        let catalog = self.store.catalog().await?;
        let (key, directory) = catalog
            .directory(&task.project_id, task.worktree_id.as_ref())
            .ok_or_else(|| AppError::not_found("任务目录"))?;
        let running = self.runs.latest(&task.id).filter(|run| !run.ended());
        let resolved = self.resolve(&task, port).await?;
        let mut blocker = running.map(|run| Blocker::Running {
            run_id: run.record.id.clone(),
        });
        if let Err(missing) = &resolved {
            blocker.get_or_insert_with(|| missing.clone());
        }
        if let (None, Some(port)) = (&blocker, port) {
            blocker = self.port_conflict(spec, port).await?;
        }
        let resolved = resolved.ok();
        let familiar = resolved.as_ref().is_some_and(|resolved| {
            let plans = self.runs.plans.lock().unwrap();
            let known = plans.confirmed.get(&task.id);
            known.is_some_and(|known| known.same_request(resolved))
        });
        let shown_cwd = match &spec.cwd[..] {
            "." => key.as_path().to_path_buf(),
            cwd => within(key.as_path(), cwd),
        };
        let preview = RunPreview {
            plan_id: None,
            name: task.name.clone(),
            revision: task.revision,
            kind: spec.kind,
            directory: directory.to_owned(),
            cwd: resolved
                .as_ref()
                .map_or(shown_cwd, |resolved| resolved.cwd.clone())
                .to_string_lossy()
                .into_owned(),
            program: resolved.as_ref().map(|resolved| ProgramFile {
                path: resolved.program.to_string_lossy().into_owned(),
                modified_ms: resolved.stamp.modified_ms,
            }),
            args: spec.arguments(port),
            command: spec.command_line(port),
            environment: environment_names(),
            port: port.map(|number| PortPlan {
                number,
                adjustable: spec.maps_port(),
            }),
            ready: spec.ready.clone(),
            familiar,
            blocker,
            task_id: task.id.clone(),
        };
        let (None, Some(resolved)) = (&preview.blocker, resolved) else {
            return Ok(preview);
        };
        Ok(RunPreview {
            plan_id: Some(self.remember_plan(holder, &preview.task_id, resolved)),
            ..preview
        })
    }

    fn remember_plan(&self, holder: &str, task: &TaskId, resolved: Resolved) -> PlanId {
        let now = self.clock.now_ms();
        let mut plans = self.runs.plans.lock().unwrap();
        // 每个窗口同时只核对一份预览，旧的随之失效。
        plans
            .pending
            .retain(|_, plan| plan.holder != holder && !plan.expired(now));
        let id = PlanId::new();
        let plan = Plan {
            holder: holder.to_owned(),
            made_ms: now,
            task_id: task.clone(),
            resolved,
            used: None,
        };
        plans.pending.insert(id.clone(), plan);
        id
    }

    /// 用预览时得到的凭据启动任务。同一个凭据重复提交，返回已经启动的那次运行。
    pub async fn start_run(self: &Arc<Self>, holder: &str, plan: &PlanId) -> AppResult<RunView> {
        let closed = self.runs.starting.lock().await;
        if *closed {
            return Err(AppError::new(ErrorCode::Cancelled, "DevDock 正在退出。"));
        }
        let (task_id, planned) = {
            let now = self.clock.now_ms();
            let plans = self.runs.plans.lock().unwrap();
            let plan = plans
                .pending
                .get(plan)
                .filter(|plan| plan.holder == holder && !plan.expired(now))
                .ok_or_else(|| plan_changed("这份预览已经失效，请重新核对。"))?;
            if let Some(run) = plan.used.as_ref().and_then(|id| self.runs.find(id)) {
                return Ok(run.view());
            }
            (plan.task_id.clone(), plan.resolved.clone())
        };
        if let Some(run) = self.runs.latest(&task_id).filter(|run| !run.ended()) {
            return Ok(run.view());
        }
        let task = self.store.task(&task_id).await?;
        let spec = usable(&task)?;
        if self.resolve(&task, planned.port).await? != Ok(planned.clone()) {
            self.runs.plans.lock().unwrap().pending.remove(plan);
            return Err(plan_changed(
                "任务、目录或程序在预览之后有变化，请重新核对。",
            ));
        }
        if let Some(port) = planned.port
            && let Some(conflict) = self.port_conflict(spec, port).await?
        {
            return Err(port_busy(&conflict));
        }
        let view = self.launch(&task, spec, &planned).await?;
        let mut plans = self.runs.plans.lock().unwrap();
        if let Some(plan) = plans.pending.get_mut(plan) {
            plan.used = Some(view.id.clone());
        }
        plans.confirmed.insert(task_id, planned);
        Ok(view)
    }

    async fn launch(
        self: &Arc<Self>,
        task: &Task,
        spec: &TaskSpec,
        planned: &Resolved,
    ) -> AppResult<RunView> {
        self.save_ends().await?;
        let id = RunId::new();
        let record = self
            .store
            .begin_run(NewRun {
                id: id.clone(),
                task_id: task.id.clone(),
                task_revision: planned.revision,
                cwd_display_path: planned.cwd.to_string_lossy().into_owned(),
                started_ms: self.clock.now_ms(),
            })
            .await
            .map_err(|error| match error {
                StoreError::Stale => plan_changed("任务在预览之后改过，请重新核对。"),
                other => other.into(),
            })?;
        if record.id != id {
            // 数据库里还有一条没有结束的记录，但它不是由现在这个 DevDock 启动的。
            return Err(StoreError::Running.into());
        }
        let (supervisor, planned) = (Arc::clone(&self.runs.supervisor), planned.clone());
        let port = planned.port;
        let launched = tokio::task::spawn_blocking(move || {
            supervisor.launch(&Launch {
                program: &planned.program,
                args: &planned.args,
                dir: &planned.cwd,
            })
        })
        .await
        .unwrap_or_else(|error| Err(LaunchError::Create(std::io::Error::other(error))));
        match launched {
            Ok(launched) => {
                let run = self.supervise(record, spec, port, launched);
                self.tasks_changed(&task.project_id);
                Ok(run.view())
            }
            Err(error) => {
                let end = RunEnd {
                    ended_ms: self.clock.now_ms().max(record.started_ms),
                    outcome: Outcome::Failed,
                    exit_code: None,
                    error: Some(ErrorCode::LaunchFailed),
                };
                self.save_end(&id, end).await;
                self.tasks_changed(&task.project_id);
                Err(launch_failed(&error))
            }
        }
    }

    /// 重新核实目录并定位程序。程序不可用时返回原因。
    async fn resolve(
        &self,
        task: &Task,
        port: Option<u16>,
    ) -> AppResult<Result<Resolved, Blocker>> {
        let spec = usable(task)?;
        let catalog = self.store.catalog().await?;
        let (key, _) = catalog
            .directory(&task.project_id, task.worktree_id.as_ref())
            .ok_or_else(|| AppError::not_found("任务目录"))?;
        let dir = verify_in_roots(&catalog.roots, key).await?;
        let cwd = match &spec.cwd[..] {
            "." => dir.clone(),
            cwd => file_in(dir.clone(), cwd).await?,
        };
        let located = match &spec.program {
            Program::Worktree { path } => located_in(dir, path).await?,
            Program::Tool { name } => self.confirmed_tool(name).await?,
        };
        let program = match located {
            Ok(program) => program,
            Err(blocker) => return Ok(Err(blocker)),
        };
        let (cwd, program, stamp) = blocking(move || {
            if !cwd.is_dir() {
                return Err(AppError::invalid(format!(
                    "工作目录不是文件夹：{}",
                    cwd.display()
                )));
            }
            let stamp = programs::stamp(&program)?;
            Ok((cwd, program, stamp))
        })
        .await?;
        Ok(Ok(Resolved {
            revision: task.revision,
            place: key.clone(),
            cwd,
            program,
            stamp,
            args: spec.arguments(port),
            port,
        }))
    }

    async fn confirmed_tool(&self, name: &str) -> AppResult<Result<PathBuf, Blocker>> {
        let confirmed = self.tool(name).await?;
        let name = name.to_owned();
        blocking(move || {
            if let Some(program) = confirmed.filter(|program| programs::check(program).is_ok()) {
                return Ok(Ok(program));
            }
            Ok::<_, AppError>(Err(Blocker::UnknownTool {
                found: programs::on_path(&name).map(|path| path.to_string_lossy().into_owned()),
                name,
            }))
        })
        .await
    }

    /// 端口现在能不能用。这只是预检，最终以程序实际监听的结果为准。
    async fn port_conflict(&self, spec: &TaskSpec, port: u16) -> AppResult<Option<Blocker>> {
        let runs = Arc::clone(&self.runs);
        let adjustable = spec.maps_port();
        blocking(move || {
            Ok::<_, AppError>(runs.occupant(port).map(|occupant| {
                Blocker::PortBusy {
                    port,
                    occupant,
                    suggestion: adjustable
                        .then(|| {
                            (port..u16::MAX)
                                .skip(1)
                                .take(PORTS_TO_TRY.into())
                                .find(|port| runs.occupant(*port).is_none())
                        })
                        .flatten(),
                }
            }))
        })
        .await
    }
}

impl Plan {
    /// 系统时间往回调过，就说不清已经过了多久，也按过期处理。
    fn expired(&self, now: i64) -> bool {
        !(self.made_ms..=self.made_ms + PLAN_LIFETIME_MS).contains(&now)
    }
}

impl Runs {
    fn occupant(&self, port: u16) -> Option<Occupant> {
        let active = self.active();
        let of_task = |name: &str| Occupant::Task {
            name: name.to_owned(),
        };
        // 任务可能刚启动，还没有开始监听。
        if let Some(run) = active.iter().find(|run| run.uses_port(port)) {
            return Some(of_task(&run.record.task_name));
        }
        let listeners = self.supervisor.listeners(port).unwrap_or_default();
        let mut reachable = listeners.iter().filter(|item| item.reaches_loopback());
        if let Some(listener) = reachable.next() {
            let Some(pid) = listener.pid else {
                return Some(Occupant::Program { name: None });
            };
            return Some(match active.iter().find(|run| run.owns(pid)) {
                Some(run) => of_task(&run.record.task_name),
                None => Occupant::Program {
                    name: self.supervisor.program_name(pid),
                },
            });
        }
        // 系统可能保留了一段端口，这种占用不会出现在监听列表里。
        match claim(port).map_err(|error| error.kind()) {
            Err(io::ErrorKind::PermissionDenied) => Some(Occupant::System),
            Err(io::ErrorKind::AddrInUse) => Some(Occupant::Program { name: None }),
            _ => None,
        }
    }
}

/// 试着占用一个端口，丢弃返回值就放开。
///
/// 只绑定，不监听。Linux 上，恰好在这时启动的其他进程会把套接字继承一小会儿，监听着的话，随后启动的
/// 服务就会发现端口被占用。
fn claim(port: u16) -> io::Result<TcpSocket> {
    let socket = TcpSocket::new_v4()?;
    // 只绑定的套接字这样设置之后，不会挡住服务监听。Windows 上它的意思是可以抢占别人的端口，而且那里的
    // 套接字本来就不会被继承。
    #[cfg(unix)]
    socket.set_reuseaddr(true)?;
    socket.bind((Ipv4Addr::LOCALHOST, port).into())?;
    Ok(socket)
}

/// 内容不能识别的任务既不预览也不启动。
fn usable(task: &Task) -> AppResult<&TaskSpec> {
    task.spec.as_ref().map_err(|broken| {
        AppError::invalid(format!(
            "这个任务需要先修复才能运行。{}编辑并保存一次即可。",
            broken.reason
        ))
    })
}

fn requested_port(spec: &TaskSpec, port: Option<u16>) -> AppResult<Option<u16>> {
    match port {
        None => Ok(spec.port),
        port if port == spec.port => Ok(port),
        Some(0) => Err(AppError::invalid("端口需要在 1 到 65535 之间。")),
        Some(_) if !spec.maps_port() => Err(AppError::invalid(
            "这个任务的参数里没有写明端口的位置，请编辑任务来换端口。",
        )),
        port => Ok(port),
    }
}

/// 在任务目录里找到程序。
async fn located_in(dir: PathBuf, path: &str) -> AppResult<Result<PathBuf, Blocker>> {
    let missing = || {
        Ok(Err(Blocker::NotBuilt {
            path: path.to_owned(),
        }))
    };
    // Windows 上可以省略 .exe。
    let mut names = vec![path.to_owned()];
    if programs::file_name(path) != path {
        names.push(programs::file_name(path));
    }
    for name in names {
        match file_in(dir.clone(), &name).await {
            Ok(program) if program.is_file() => {
                programs::check(&program)?;
                return Ok(Ok(program));
            }
            Err(error) if error.code != ErrorCode::PathMissing => return Err(error),
            _ => {}
        }
    }
    missing()
}

/// Windows 用 `=C:` 这样的名称记录各盘的当前目录，它们不是用户设置的变量。
fn environment_names() -> Vec<String> {
    let mut names: Vec<_> = std::env::vars_os()
        .map(|(name, _)| name.to_string_lossy().into_owned())
        .filter(|name| !name.starts_with('='))
        .collect();
    names.sort_by_key(|name| name.to_uppercase());
    names
}

fn plan_changed(message: &str) -> AppError {
    AppError::new(ErrorCode::PlanChanged, message)
}

fn port_busy(conflict: &Blocker) -> AppError {
    let error = |message| AppError::new(ErrorCode::PortBusy, message);
    match conflict {
        Blocker::PortBusy {
            port, suggestion, ..
        } => error(format!("端口 {port} 刚刚被占用，任务没有启动。"))
            .with("port", *port)
            .with("suggestion", *suggestion),
        _ => error("端口已被占用，任务没有启动。".to_owned()),
    }
}

fn launch_failed(error: &LaunchError) -> AppError {
    let hint = match error {
        LaunchError::Create(error) => hint(error.raw_os_error()),
        LaunchError::Manage(_) => None,
    };
    let message = match hint {
        Some(hint) => format!("{error}。{hint}"),
        None => error.to_string(),
    };
    AppError::new(ErrorCode::LaunchFailed, message)
}

/// 常见错误码的说明。系统自己的说法往往看不出该怎么办。
fn hint(code: Option<i32>) -> Option<&'static str> {
    if !cfg!(windows) {
        return None;
    }
    match code? {
        5 => Some("系统拒绝运行这个文件，可能被安全软件拦截。"),
        193 => Some("这个文件不是能在这台电脑上运行的 Windows 程序。"),
        216 => Some("这个程序是为另一种处理器构建的。"),
        225 => Some("这个文件被 Windows 安全中心拦截。"),
        740 => Some("它需要管理员权限，DevDock 不会提升权限。"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use super::*;

    #[test]
    fn checking_a_port_finds_a_service_that_listens_on_it() {
        let service = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = service.local_addr().unwrap().port();
        let refused = claim(port).unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::AddrInUse);
    }

    /// 套接字被别的进程继承时，相当于检查之后没有放开。
    #[cfg(unix)]
    #[test]
    fn a_check_that_is_not_closed_yet_does_not_block_a_service() {
        let held = claim(0).unwrap();
        let port = held.local_addr().unwrap().port();
        TcpListener::bind((Ipv4Addr::LOCALHOST, port)).unwrap();
    }
}
