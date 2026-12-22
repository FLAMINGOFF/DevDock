//! 正在进行的运行：状态、输出和停止。
//!
//! 只有这次打开 DevDock 之后启动的运行才在这里，停止时用的是启动时得到的进程树。数据库里的
//! 记录只有摘要，不能用来控制进程。

use std::collections::HashMap;
use std::io::Read;
use std::net::IpAddr;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use serde::Serialize;
use tokio::sync::{oneshot, watch};
use ts_rs::TS;

use super::launch::Plans;
use super::{App, blocking};
use crate::adapters::health;
use crate::adapters::process::{self, Launched, ProcessSupervisor, ProcessTree};
use crate::domain::ids::{ProjectId, RunId, TaskId, WorktreeId};
use crate::domain::log::{LogBatch, LogBuffer, LogStream};
use crate::domain::run::{
    Health, Outcome, Phase, PortClaim, PortSignal, Readiness, RunEnd, RunRecord,
};
use crate::domain::task::{Ready, TaskKind, TaskSpec};
use crate::error::{AppError, AppResult, ErrorCode};

/// 请求停止后等这么久，程序还没有退出就要由用户决定是否强制结束。
const STOP_PATIENCE: Duration = Duration::from_secs(5);
/// 主进程退出后，留给其余成员自行结束的时间。
const LINGER: Duration = Duration::from_secs(1);
/// 全部成员结束后，输出最多再读这么久。
const DRAIN: Duration = Duration::from_secs(2);
/// 退出 DevDock 时等待程序自行结束的时间。
const QUIT_PATIENCE: Duration = Duration::from_secs(3);

/// 就绪之前检查得勤一些，之后只确认它没有变坏。
const EAGER: Duration = Duration::from_millis(300);
const RELAXED: Duration = Duration::from_secs(3);
const CHECK_LIMIT: Duration = Duration::from_secs(2);

/// 结果写不进数据库时，隔这么久再试，之后逐次加倍。
const SAVE_AGAIN: Duration = Duration::from_millis(500);
const SAVE_AGAIN_AT_MOST: Duration = Duration::from_secs(60);

/// 输出合并这么久、或够这么多再交给界面。
const GATHER: Duration = Duration::from_millis(100);
const FRAME_BYTES: usize = 64 * 1024;
/// 没有变化时最多等这么久，然后返回一次原样的状态。
const FRAME_WAIT: Duration = Duration::from_secs(15);

/// 已结束的运行最多保留这么多份输出。
const KEPT: usize = 10;

pub(super) struct Runs {
    pub supervisor: Arc<dyn ProcessSupervisor>,
    pub plans: Mutex<Plans>,
    /// 一次只处理一个启动请求，端口预检和登记之间不会插进另一个任务。
    ///
    /// 值为真时已经在退出，不再启动任何任务。
    pub starting: tokio::sync::Mutex<bool>,
    /// 按启动顺序排列。
    kept: Mutex<Vec<Arc<LiveRun>>>,
    unsaved: Mutex<Unsaved>,
}

/// 已经得到结果、但还没有写进数据库的运行。数据库可能正被别的程序占用，也可能磁盘已满。
#[derive(Default)]
struct Unsaved {
    ends: Vec<(RunId, RunEnd)>,
    /// 后台正在重试。
    retrying: bool,
}

impl Default for Runs {
    fn default() -> Self {
        Self {
            supervisor: process::system(),
            plans: Mutex::default(),
            starting: tokio::sync::Mutex::default(),
            kept: Mutex::default(),
            unsaved: Mutex::default(),
        }
    }
}

impl Runs {
    pub fn find(&self, id: &RunId) -> Option<Arc<LiveRun>> {
        let kept = self.kept.lock().unwrap();
        kept.iter().find(|run| &run.record.id == id).cloned()
    }

    /// 任务在这次打开 DevDock 以来最近的一次运行。
    pub fn latest(&self, task: &TaskId) -> Option<Arc<LiveRun>> {
        let kept = self.kept.lock().unwrap();
        let mut newest_first = kept.iter().rev();
        newest_first
            .find(|run| &run.record.task_id == task)
            .cloned()
    }

    pub fn active(&self) -> Vec<Arc<LiveRun>> {
        let kept = self.kept.lock().unwrap();
        kept.iter().filter(|run| !run.ended()).cloned().collect()
    }

    /// 任务开始新的运行后，不再保留它上一次的输出。
    pub fn keep(&self, run: Arc<LiveRun>) {
        let mut kept = self.kept.lock().unwrap();
        kept.retain(|other| other.record.task_id != run.record.task_id);
        kept.push(run);
        let excess = kept
            .iter()
            .filter(|run| run.ended())
            .count()
            .saturating_sub(KEPT);
        let mut dropped = 0;
        kept.retain(|run| {
            let drop = dropped < excess && run.ended();
            dropped += usize::from(drop);
            !drop
        });
    }

    pub fn forget(&self, task: &TaskId) {
        let mut kept = self.kept.lock().unwrap();
        kept.retain(|run| &run.record.task_id != task);
    }

    /// 还没有写进数据库的结果。
    pub fn unsaved_end(&self, id: &RunId) -> Option<RunEnd> {
        let unsaved = self.unsaved.lock().unwrap();
        let mut ends = unsaved.ends.iter();
        ends.find(|(run, _)| run == id).map(|(_, end)| end.clone())
    }
}

/// 一次运行的当前状态。进程、端口和就绪是三个独立的信号。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RunView {
    pub id: RunId,
    pub task_id: TaskId,
    pub project_id: ProjectId,
    pub worktree_id: Option<WorktreeId>,
    pub name: String,
    pub revision: u32,
    pub kind: TaskKind,
    pub directory: String,
    pub command: String,
    pub started_ms: i64,
    pub phase: Phase,
    pub port: Option<u16>,
    /// 启动时的就绪检查。任务之后改过，也仍然按它检查。
    pub ready: Option<Ready>,
    /// 端口由谁监听。任务不使用端口时为空。
    pub listening: Option<PortSignal>,
    /// 就绪检查的结论。没有设置检查时为空。
    pub health: Option<Health>,
    /// 能证明由这次运行应答的地址。
    pub url: Option<String>,
    /// 已经请求停止。
    pub stopping: Option<Stopping>,
    pub end: Option<RunEnd>,
    /// 主进程退出后仍在运行、由 DevDock 一并结束的程序。
    pub leftovers: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum Stopping {
    /// 已转达停止请求，正在等程序退出。
    Asked,
    /// 程序没有响应，或没有办法转达。需要用户确认是否强制结束。
    Unresponsive,
}

/// 从某个位置之后读到的状态和输出。
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RunFrame {
    pub run: RunView,
    pub log: LogBatch,
    /// 下次带上它，只有出现更新的内容才会返回。
    pub version: u64,
}

pub(super) struct LiveRun {
    pub record: RunRecord,
    kind: TaskKind,
    command: String,
    port: Option<u16>,
    ready: Option<Ready>,
    tree: Arc<dyn ProcessTree>,
    state: Mutex<State>,
    log: Mutex<LogBuffer>,
    /// 状态或输出每变一次加一。
    version: watch::Sender<u64>,
}

#[derive(Default)]
struct State {
    claim: Option<PortClaim>,
    health: Option<Health>,
    stopping: Option<Stopping>,
    end: Option<RunEnd>,
    leftovers: Vec<String>,
}

impl LiveRun {
    pub fn ended(&self) -> bool {
        self.state.lock().unwrap().end.is_some()
    }

    pub fn uses_port(&self, port: u16) -> bool {
        self.port == Some(port) && !self.ended()
    }

    pub fn owns(&self, pid: u32) -> bool {
        !self.ended()
            && self
                .tree
                .members()
                .is_ok_and(|members| members.contains(&pid))
    }

    pub fn view(&self) -> RunView {
        let state = self.state.lock().unwrap();
        let claim = state.claim.as_ref();
        let ready = claim.is_some_and(|claim| claim.signal == PortSignal::Owned)
            && state.health == Some(Health::Passed);
        let record = &self.record;
        RunView {
            id: record.id.clone(),
            task_id: record.task_id.clone(),
            project_id: record.project_id.clone(),
            worktree_id: record.worktree_id.clone(),
            name: record.task_name.clone(),
            revision: record.task_revision,
            kind: self.kind,
            directory: record.cwd_display_path.clone(),
            command: self.command.clone(),
            started_ms: record.started_ms,
            phase: match &*state {
                State { end: Some(_), .. } => Phase::Ended,
                State {
                    stopping: Some(_), ..
                } => Phase::Stopping,
                _ if ready => Phase::Ready,
                _ => Phase::Running,
            },
            port: self.port,
            ready: self.ready.clone(),
            listening: claim.map(|claim| claim.signal),
            health: state.health.clone(),
            url: claim
                .zip(self.port)
                .and_then(|(claim, port)| url(claim, port)),
            stopping: state.stopping,
            end: state.end.clone(),
            leftovers: state.leftovers.clone(),
        }
    }

    fn touch(&self) {
        self.version.send_modify(|version| *version += 1);
    }

    fn append(&self, stream: LogStream, chunk: &[u8]) {
        self.log.lock().unwrap().append(stream, chunk);
        self.touch();
    }

    async fn until_ended(&self) {
        let mut version = self.version.subscribe();
        while !self.ended() && version.changed().await.is_ok() {}
    }

    /// 请用户确认之前，先让程序自己退出。
    async fn ask_to_stop(self: &Arc<Self>) -> AppResult<bool> {
        let tree = Arc::clone(&self.tree);
        blocking(move || Ok::<_, AppError>(tree.interrupt())).await
    }

    async fn kill(&self) -> AppResult<()> {
        let tree = Arc::clone(&self.tree);
        blocking(move || tree.kill()).await.map_err(|error| {
            AppError::new(
                ErrorCode::Internal,
                format!("没有结束进程：{}", error.message),
            )
        })
    }
}

/// 两个回环地址都由这次运行应答时用 `localhost`，否则写出具体地址。
fn url(claim: &PortClaim, port: u16) -> Option<String> {
    let host = match claim.addresses[..] {
        [] => return None,
        [IpAddr::V6(address)] => format!("[{address}]"),
        [address] => address.to_string(),
        _ => "localhost".to_owned(),
    };
    Some(format!("http://{host}:{port}/"))
}

impl App {
    /// 打开数据之后先调用一次，返回上次没有正常结束的运行数。
    pub async fn close_interrupted_runs(&self) -> AppResult<usize> {
        let now = self.clock.now_ms();
        Ok(self.store.interrupt_unfinished(now).await?)
    }

    /// 全部正在进行的运行，先启动的在前。
    pub async fn active_runs(&self) -> AppResult<Vec<RunView>> {
        // 许可 Git 之后项目可能合并，归属以数据库为准。
        let homes: HashMap<_, _> = self
            .store
            .active_runs()
            .await?
            .into_iter()
            .map(|record| (record.id, record.project_id))
            .collect();
        let mut runs = self.running();
        for run in &mut runs {
            if let Some(home) = homes.get(&run.id) {
                run.project_id = home.clone();
            }
        }
        Ok(runs)
    }

    /// 与 [`Self::active_runs`] 相同，但只看内存，退出前用它判断还有没有任务。
    pub fn running(&self) -> Vec<RunView> {
        self.runs.active().iter().map(|run| run.view()).collect()
    }

    /// 服务的本机地址。只有确认由这次运行监听之后才有。
    pub fn run_url(&self, id: &RunId) -> AppResult<String> {
        let run = self.runs.find(id).ok_or_else(run_finished)?;
        run.view()
            .url
            .ok_or_else(|| AppError::not_found("这次运行监听的地址"))
    }

    /// 等待并读取一次运行的状态与输出。
    ///
    /// `after` 是已读到的行号，`seen` 是上次返回的版本。没有新内容时最多等 15 秒。每次调用只
    /// 返回一批，界面处理完才会要下一批，所以输出再快也不会在界面里越积越多。
    pub async fn watch_run(&self, id: &RunId, after: u64, seen: u64) -> AppResult<RunFrame> {
        let run = self.runs.find(id).ok_or_else(run_finished)?;
        let mut version = run.version.subscribe();
        let changed = async {
            while *version.borrow_and_update() <= seen {
                if version.changed().await.is_err() {
                    break;
                }
            }
        };
        let changed = tokio::time::timeout(FRAME_WAIT, changed).await.is_ok();
        if changed && seen > 0 && !run.ended() {
            tokio::time::sleep(GATHER).await;
        }
        // 先记下版本再读内容，读取期间的变化留给下一次。
        let version = *run.version.borrow();
        let view = run.view();
        let log = run.log.lock().unwrap().read(after, FRAME_BYTES);
        Ok(RunFrame {
            run: view,
            // 还有没读完的行时，下一次调用立即返回。
            version: version - u64::from(log.more),
            log,
        })
    }

    /// 停止一次由 DevDock 启动、仍在进行的运行。
    ///
    /// 先转达停止请求。程序没有响应时，用户确认后再以 `force` 结束整棵进程树。
    pub async fn stop_run(&self, id: &RunId, force: bool) -> AppResult<()> {
        let run = self.runs.find(id).filter(|run| !run.ended());
        let run = run.ok_or_else(run_finished)?;
        let already = {
            let mut state = run.state.lock().unwrap();
            let already = state.stopping.is_some();
            state.stopping.get_or_insert(Stopping::Asked);
            already
        };
        self.run_changed(&run);
        if force {
            return run.kill().await;
        }
        if already {
            return Ok(());
        }
        if run.ask_to_stop().await? {
            let waited = tokio::time::timeout(STOP_PATIENCE, run.until_ended()).await;
            if waited.is_ok() {
                return Ok(());
            }
        }
        run.state.lock().unwrap().stopping = Some(Stopping::Unresponsive);
        self.run_changed(&run);
        Ok(())
    }

    /// 停止全部运行并等待记录写完，用于退出和关闭数据文件之前。
    pub async fn stop_all_runs(&self) {
        *self.runs.starting.lock().await = true;
        let runs = self.runs.active();
        let stops = runs.iter().map(|run| async {
            run.state
                .lock()
                .unwrap()
                .stopping
                .get_or_insert(Stopping::Asked);
            self.run_changed(run);
            let asked = run.ask_to_stop().await.unwrap_or(false);
            if asked {
                let _ = tokio::time::timeout(QUIT_PATIENCE, run.until_ended()).await;
            }
            if !run.ended() {
                let _ = run.kill().await;
                let _ = tokio::time::timeout(QUIT_PATIENCE, run.until_ended()).await;
            }
        });
        futures_util::future::join_all(stops).await;
        // 仍然写不进去的，下次打开时标为中断。
        let _ = self.save_ends().await;
    }

    pub(super) fn run_changed(&self, run: &LiveRun) {
        run.touch();
        self.tasks_changed(&run.record.project_id);
    }

    /// 接管刚启动的进程，直到它结束。
    pub(super) fn supervise(
        self: &Arc<Self>,
        record: RunRecord,
        spec: &TaskSpec,
        port: Option<u16>,
        launched: Launched,
    ) -> Arc<LiveRun> {
        let run = Arc::new(LiveRun {
            record,
            kind: spec.kind,
            command: spec.command_line(port),
            port,
            ready: spec.ready.clone(),
            tree: launched.tree,
            state: Mutex::new(State {
                claim: port.map(|_| PortClaim::of(&[], &[])),
                health: spec.ready.as_ref().map(|_| Health::Waiting),
                ..State::default()
            }),
            log: Mutex::default(),
            version: watch::Sender::new(1),
        });
        self.runs.keep(Arc::clone(&run));
        let readers = [
            read_output(&run, LogStream::Stdout, launched.stdout),
            read_output(&run, LogStream::Stderr, launched.stderr),
        ];
        let (reply, exited) = oneshot::channel();
        let tree = Arc::clone(&run.tree);
        std::thread::spawn(move || {
            let _ = reply.send(tree.wait().ok().flatten());
        });
        let (app, live) = (Arc::clone(self), Arc::clone(&run));
        tokio::spawn(async move {
            let code = tokio::select! {
                code = exited => code.ok().flatten(),
                () = app.keep_checking(&live) => unreachable!("检查不会自己结束"),
            };
            app.wrap_up(&live, code, readers).await;
        });
        run
    }

    /// 反复核对端口归属和健康状态，直到被取消。
    async fn keep_checking(&self, run: &LiveRun) {
        let Some(port) = run.port else {
            return std::future::pending().await;
        };
        let started = Instant::now();
        let mut readiness = run.ready.as_ref().map(Readiness::new);
        let mut answered = None;
        loop {
            let claim = self.port_claim(run, port).await;
            if let (Some(rule), Some(readiness)) = (&run.ready, &mut readiness) {
                let result = check_health(&claim, port, rule, &mut answered).await;
                readiness.observe(started.elapsed(), result);
            }
            let health = readiness.as_ref().map(|it| it.health().clone());
            let settled = match &health {
                Some(health) => health != &Health::Waiting,
                None => claim.signal == PortSignal::Owned,
            };
            let changed = {
                let mut state = run.state.lock().unwrap();
                let (claim, health) = (Some(claim), health);
                let changed = state.claim != claim || state.health != health;
                state.claim = claim;
                state.health = health;
                changed
            };
            if changed {
                self.run_changed(run);
            }
            tokio::time::sleep(if settled { RELAXED } else { EAGER }).await;
        }
    }

    async fn port_claim(&self, run: &LiveRun, port: u16) -> PortClaim {
        let (supervisor, tree) = (Arc::clone(&self.runs.supervisor), Arc::clone(&run.tree));
        let claim = blocking(move || {
            let listeners = supervisor.listeners(port)?;
            Ok::<_, std::io::Error>(PortClaim::of(&listeners, &tree.members()?))
        });
        claim.await.unwrap_or(PortClaim {
            signal: PortSignal::Unknown,
            addresses: Vec::new(),
        })
    }

    /// 主进程已经退出：回收其余成员，读完输出，写下结果。
    async fn wrap_up(
        self: &Arc<Self>,
        run: &LiveRun,
        code: Option<i32>,
        readers: [oneshot::Receiver<()>; 2],
    ) {
        let leftovers = self.reap(run).await;
        let _ = tokio::time::timeout(DRAIN, futures_util::future::join_all(readers)).await;
        let stopped = run.state.lock().unwrap().stopping.is_some();
        let (outcome, error) = Outcome::of(run.kind, stopped, code);
        let end = RunEnd {
            ended_ms: self.clock.now_ms().max(run.record.started_ms),
            outcome,
            exit_code: code,
            error,
        };
        self.save_end(&run.record.id, end.clone()).await;
        {
            let mut state = run.state.lock().unwrap();
            state.claim = None;
            state.health = None;
            state.stopping = None;
            state.leftovers = leftovers;
            state.end = Some(end);
        }
        self.run_changed(run);
    }

    /// 等其余成员自行结束，超时后一并结束，返回被结束的程序。
    async fn reap(&self, run: &LiveRun) -> Vec<String> {
        let deadline = Instant::now() + LINGER;
        loop {
            let (supervisor, tree) = (Arc::clone(&self.runs.supervisor), Arc::clone(&run.tree));
            let left = blocking(move || {
                let members = tree.members()?;
                let names = members
                    .into_iter()
                    .filter_map(|pid| supervisor.program_name(pid));
                // 控制台窗口的宿主由系统启动，随最后一个控制台程序自行退出。
                Ok::<_, std::io::Error>(names.filter(|name| name != "conhost.exe").collect())
            });
            let left: Vec<_> = left.await.unwrap_or_default();
            if !left.is_empty() && Instant::now() < deadline {
                tokio::time::sleep(Duration::from_millis(50)).await;
                continue;
            }
            // 数不清时也结束一次，对空的进程树没有影响。
            let _ = run.kill().await;
            return left;
        }
    }

    /// 写下一次运行的结果。暂时写不进去时先记在内存里，由后台重试。
    pub(super) async fn save_end(self: &Arc<Self>, id: &RunId, end: RunEnd) {
        if self.store.finish_run(id, end.clone()).await.is_ok() {
            return;
        }
        let mut unsaved = self.runs.unsaved.lock().unwrap();
        unsaved.ends.push((id.clone(), end));
        if !std::mem::replace(&mut unsaved.retrying, true) {
            tokio::spawn(keep_saving(Arc::downgrade(self)));
        }
    }

    /// 立即补写还没有写进数据库的结果。
    ///
    /// 数据库里没有结果的运行看起来仍在进行。凡是要求任务已经结束的操作，都先调用这里。
    pub(super) async fn save_ends(&self) -> AppResult<()> {
        loop {
            let first = self.runs.unsaved.lock().unwrap().ends.first().cloned();
            let Some((id, end)) = first else {
                return Ok(());
            };
            self.store.finish_run(&id, end).await.map_err(|error| {
                let error = AppError::from(error);
                let message = format!(
                    "有任务已经结束，但结果还没有写进历史记录，请稍后再试。{}",
                    error.message
                );
                AppError::new(error.code, message)
            })?;
            let mut unsaved = self.runs.unsaved.lock().unwrap();
            unsaved.ends.retain(|(run, _)| run != &id);
        }
    }
}

/// 反复补写，直到全部写完。等待期间不占着应用，不妨碍关闭数据文件。
async fn keep_saving(app: Weak<App>) {
    let mut pause = SAVE_AGAIN;
    loop {
        tokio::time::sleep(pause).await;
        let Some(app) = app.upgrade() else {
            return;
        };
        let _ = app.save_ends().await;
        let mut unsaved = app.runs.unsaved.lock().unwrap();
        if unsaved.ends.is_empty() {
            unsaved.retrying = false;
            return;
        }
        pause = (pause * 2).min(SAVE_AGAIN_AT_MOST);
    }
}

fn run_finished() -> AppError {
    AppError::new(
        ErrorCode::RunFinished,
        "这次运行已经结束，或不是由现在这个 DevDock 启动的。",
    )
}

/// 检查服务是否就绪。监听 `[::]` 的程序可能只接受 IPv6，所以归它应答的两个回环地址都要试。
///
/// `answered` 记住上次符合要求的地址，下次先问它，免得每次都等另一个地址超时。
async fn check_health(
    claim: &PortClaim,
    port: u16,
    rule: &Ready,
    answered: &mut Option<IpAddr>,
) -> Result<(), String> {
    let mut addresses = claim.addresses.clone();
    addresses.sort_by_key(|address| Some(*address) != *answered);
    let (mut unfit, mut silent) = (None, None);
    for address in addresses {
        let place = (address, port).into();
        match health::get(place, rule.path(), rule.needs_body(), CHECK_LIMIT).await {
            Ok(reply) => match rule.judge(reply.status, &reply.body) {
                Ok(()) => {
                    *answered = Some(address);
                    return Ok(());
                }
                Err(reason) => unfit = unfit.or(Some(reason)),
            },
            Err(reason) => silent = silent.or(Some(reason)),
        }
    }
    // 有响应但不符合，比连接不上更能说明问题。
    Err(unfit.or(silent).unwrap_or_else(|| match claim.signal {
        PortSignal::Closed => format!("端口 {port} 还没有程序在监听。"),
        PortSignal::Foreign => format!("端口 {port} 由其他程序监听，没有向它发送检查请求。"),
        _ => format!("不能确定端口 {port} 由谁监听，没有发送检查请求。"),
    }))
}

/// 在单独的线程里读完一条输出流。接收端在读完后得到通知。
fn read_output(
    run: &Arc<LiveRun>,
    stream: LogStream,
    mut pipe: Box<dyn Read + Send>,
) -> oneshot::Receiver<()> {
    let (done, finished) = oneshot::channel();
    let run = Arc::clone(run);
    std::thread::spawn(move || {
        let mut chunk = vec![0; FRAME_BYTES];
        loop {
            match pipe.read(&mut chunk) {
                Ok(0) => break,
                Ok(count) => run.append(stream, &chunk[..count]),
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        run.log.lock().unwrap().close(stream);
        run.touch();
        let _ = done.send(());
    });
    finished
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::net::Ipv4Addr;

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;

    const FIRST: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
    const SECOND: IpAddr = IpAddr::V4(Ipv4Addr::new(127, 0, 0, 2));

    fn rule() -> Ready {
        Ready::Http {
            path: "/".into(),
            status: 200,
            json_equals: BTreeMap::new(),
            timeout_ms: 1_000,
        }
    }

    fn owned(addresses: &[IpAddr]) -> PortClaim {
        PortClaim {
            signal: PortSignal::Owned,
            addresses: addresses.to_vec(),
        }
    }

    /// 在一个地址上一直用同一个状态码应答，返回端口。
    async fn answer(address: IpAddr, port: u16, status: u16) -> u16 {
        let listener = TcpListener::bind((address, port)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let _ = stream.read(&mut [0; 1024]).await;
                let reply = format!("HTTP/1.1 {status} X\r\nContent-Length: 0\r\n\r\n");
                let _ = stream.write_all(reply.as_bytes()).await;
            }
        });
        port
    }

    #[tokio::test]
    async fn any_loopback_address_that_answers_makes_the_service_ready() {
        // 只有第二个地址有人应答，和只接受 IPv6 的服务一样。
        let port = answer(SECOND, 0, 200).await;
        let claim = owned(&[FIRST, SECOND]);
        let mut answered = None;
        let result = check_health(&claim, port, &rule(), &mut answered).await;
        assert_eq!((result, answered), (Ok(()), Some(SECOND)));

        // 记住的地址先问。它符合就不再问别的，哪怕别的地址现在答得不对。
        answer(FIRST, port, 500).await;
        let result = check_health(&claim, port, &rule(), &mut answered).await;
        assert_eq!((result, answered), (Ok(()), Some(SECOND)));
        // 换了地址也能重新找到。
        let mut answered = Some(FIRST);
        let result = check_health(&claim, port, &rule(), &mut answered).await;
        assert_eq!((result, answered), (Ok(()), Some(SECOND)));
    }

    #[tokio::test]
    async fn a_wrong_answer_explains_more_than_a_refused_connection() {
        let port = answer(SECOND, 0, 503).await;
        for addresses in [[FIRST, SECOND], [SECOND, FIRST]] {
            let result = check_health(&owned(&addresses), port, &rule(), &mut None).await;
            assert_eq!(result, Err("返回 503，期望 200。".into()));
        }
        // 没有人应答时，Windows 要过两秒才报告连接不上，也可能先到检查的时限。
        let result = check_health(&owned(&[FIRST]), port, &rule(), &mut None).await;
        let reason = result.unwrap_err();
        assert!(!reason.contains("返回"), "{reason}");
    }

    #[tokio::test]
    async fn nothing_is_asked_unless_the_port_is_ours() {
        // 真有人应答，也不能替别的程序证明就绪。
        let port = answer(FIRST, 0, 200).await;
        for (signal, reason) in [
            (PortSignal::Closed, "还没有程序在监听"),
            (PortSignal::Foreign, "由其他程序监听"),
            (PortSignal::Unknown, "不能确定"),
        ] {
            let claim = PortClaim {
                signal,
                addresses: Vec::new(),
            };
            let mut answered = Some(FIRST);
            let result = check_health(&claim, port, &rule(), &mut answered).await;
            assert!(result.unwrap_err().contains(reason), "{signal:?}");
        }
    }

    #[test]
    fn the_address_shown_is_one_that_really_answers() {
        let v6 = IpAddr::V6(std::net::Ipv6Addr::LOCALHOST);
        let shown = |addresses: &[IpAddr]| url(&owned(addresses), 8080);
        assert_eq!(shown(&[]), None);
        assert_eq!(shown(&[FIRST]).unwrap(), "http://127.0.0.1:8080/");
        assert_eq!(shown(&[v6]).unwrap(), "http://[::1]:8080/");
        assert_eq!(shown(&[FIRST, v6]).unwrap(), "http://localhost:8080/");
    }
}
