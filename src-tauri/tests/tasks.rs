//! 任务从预览到退出：验收用例 R1、R2、R3，以及它们依赖的约束。
//!
//! 每个用例都运行真实的演示程序。

mod support;

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU16, Ordering};
use std::time::{Duration, Instant};

use devdock_core::adapters::git::{GitCli, GitReader};
use devdock_core::app::{
    Blocker, BookmarkDraft, Occupant, RunFrame, RunPreview, RunView, Stopping, TaskDraft, TaskSeen,
    TaskView,
};
use devdock_core::domain::catalog::Project;
use devdock_core::domain::ids::{ProjectId, RootId, RunId, TaskId};
use devdock_core::domain::log::{LogLine, MAX_LINES};
use devdock_core::domain::run::{Health, Outcome, Phase, PortSignal};
use devdock_core::domain::task::{Program, Ready, TaskKind, TaskSpec};
use devdock_core::{App, AppResult, ErrorCode, sample};
use support::*;
use tokio::net::TcpSocket;

const DEMO: &str = env!("CARGO_BIN_EXE_harbor-demo");
const PROGRAM: &str = "bin/harbor.exe";
const WINDOW: &str = "main";
const PATIENCE: Duration = Duration::from_secs(30);

/// 一个带有演示程序的项目。
struct Harbor {
    bench: Bench,
    app: Arc<App>,
    root: RootId,
    project: Project,
}

impl Harbor {
    async fn new() -> Self {
        let bench = Bench::new();
        let dir = bench.folder("Harbor", &["go.mod"]);
        install(&dir.join(PROGRAM));
        let app = Arc::new(bench.open());
        let root = add_root(&app, &bench.work()).await;
        scan(&app, &root).await;
        let project = project_at(&app, "Harbor").await;
        Self {
            bench,
            app,
            root,
            project,
        }
    }

    /// 应用自带的样例。
    async fn sample() -> Self {
        let bench = Bench::new();
        let workspace = bench.outside("sample");
        let git = GitCli::detect();
        sample::generate(git.program().unwrap(), Some(DEMO.as_ref()), &workspace).unwrap();
        until_runnable(&workspace.join(sample::HARBOR).join(PROGRAM));
        let app = Arc::new(bench.open());
        sample::register(&app, &workspace).await.unwrap();
        let project = project_at(&app, sample::HARBOR).await;
        Self {
            bench,
            app,
            root: project.root_id.clone(),
            project,
        }
    }

    fn dir(&self) -> PathBuf {
        self.bench.work().join("Harbor")
    }

    async fn save(&self, name: &str, spec: TaskSpec) -> TaskId {
        self.app.save_task(self.draft(name, spec)).await.unwrap()
    }

    fn draft(&self, name: &str, spec: TaskSpec) -> TaskDraft {
        TaskDraft {
            seen: None,
            project_id: self.project.id.clone(),
            worktree_id: None,
            name: name.into(),
            spec,
        }
    }

    async fn prepare(&self, task: &TaskId, port: Option<u16>) -> RunPreview {
        self.app.prepare_run(WINDOW, task, port).await.unwrap()
    }

    /// 核对并启动。
    async fn run(&self, task: &TaskId) -> RunView {
        let preview = self.prepare(task, None).await;
        let plan = preview
            .plan_id
            .unwrap_or_else(|| panic!("{:?}", preview.blocker));
        self.app.start_run(WINDOW, &plan).await.unwrap()
    }

    /// 跟随一次运行，直到满足条件。返回当时的状态和到那时为止的输出。
    async fn follow(&self, id: &RunId, done: impl Fn(&RunFrame) -> bool) -> Followed {
        let mut followed = Followed::default();
        let (mut after, mut seen) = (0, 0);
        let deadline = Instant::now() + PATIENCE;
        loop {
            assert!(Instant::now() < deadline, "等不到预期的状态：{followed:?}");
            let frame = self.app.watch_run(id, after, seen).await.unwrap();
            (after, seen) = (frame.log.last, frame.version);
            followed.missed += frame.log.missed;
            let finished = done(&frame);
            followed.lines.extend(frame.log.lines);
            followed.run = Some(frame.run);
            if finished {
                return followed;
            }
        }
    }

    async fn until_ready(&self, id: &RunId) -> RunView {
        let ready = self.follow(id, |frame| frame.run.phase == Phase::Ready);
        ready.await.run.unwrap()
    }

    async fn until_ended(&self, id: &RunId) -> Followed {
        self.follow(id, |frame| frame.run.end.is_some() && !frame.log.more)
            .await
    }

    async fn stop(&self, id: &RunId) -> RunView {
        self.app.stop_run(id, false).await.unwrap();
        self.until_ended(id).await.run.unwrap()
    }

    /// 占住数据库的写锁，和另一个程序正在写入时一样。
    fn lock(&self) -> rusqlite::Connection {
        let lock = rusqlite::Connection::open(self.bench.database()).unwrap();
        lock.execute_batch("BEGIN IMMEDIATE").unwrap();
        lock
    }

    /// 数据文件里记下的结果。还没有写入时为空。
    fn stored_outcome(&self, id: &RunId) -> Option<String> {
        let connection = rusqlite::Connection::open(self.bench.database()).unwrap();
        let sql = "SELECT outcome FROM runs WHERE id = ?1";
        connection
            .query_row(sql, [id.as_str()], |row| row.get(0))
            .unwrap()
    }

    async fn view(&self, task: &TaskId) -> TaskView {
        let board = self.app.task_board(&self.project.id).await.unwrap();
        board
            .tasks
            .into_iter()
            .find(|view| &view.id == task)
            .unwrap()
    }
}

#[derive(Debug, Default)]
struct Followed {
    run: Option<RunView>,
    lines: Vec<LogLine>,
    missed: u64,
}

impl Followed {
    /// 含有 `text` 的一行里，它后面的部分。
    fn after(&self, text: &str) -> &str {
        let mut lines = self.lines.iter();
        let found = lines.find_map(|line| Some(line.text.split_once(text)?.1.trim()));
        found.unwrap_or_else(|| panic!("输出里没有「{text}」：{:?}", self.lines))
    }
}

/// 把演示程序放到指定位置。
fn install(target: &Path) {
    std::fs::create_dir_all(target.parent().unwrap()).unwrap();
    std::fs::copy(DEMO, target).unwrap();
    until_runnable(target);
}

/// 别的测试可能恰好在复制时启动程序，并短暂继承了写文件的句柄，此时还不能运行它。
fn until_runnable(program: &Path) {
    let deadline = Instant::now() + PATIENCE;
    while Command::new(program).args(["exit", "0"]).status().is_err() {
        assert!(Instant::now() < deadline, "演示程序一直不能运行");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// 在系统自动分配的范围之外选一个空闲端口，不会和随机端口冲突。
fn free_port() -> u16 {
    static NEXT: AtomicU16 = AtomicU16::new(0);
    let start = 20_000 + (std::process::id() % 100) as u16 * 100;
    loop {
        let port = start + NEXT.fetch_add(2, Ordering::Relaxed) % 10_000;
        if is_free(port) {
            return port;
        }
    }
}

/// 只绑定，不监听。别的测试恰好在这时启动程序，会把套接字继承一小会儿，监听着就会挡住随后启动的服务。
fn is_free(port: u16) -> bool {
    let socket = TcpSocket::new_v4().unwrap();
    #[cfg(unix)]
    socket.set_reuseaddr(true).unwrap();
    socket.bind(([127, 0, 0, 1], port).into()).is_ok()
}

fn task(kind: TaskKind, args: &[&str]) -> TaskSpec {
    let program = Program::Worktree {
        path: PROGRAM.into(),
    };
    TaskSpec::new(
        kind,
        program,
        args.iter().map(|arg| (*arg).into()).collect(),
    )
}

/// 设计稿里的演示服务。
fn service(port: u16, extra: &[&str]) -> TaskSpec {
    let mut args = vec!["demo", "-listen", "127.0.0.1:{port}"];
    args.extend(extra);
    TaskSpec {
        port: Some(port),
        ready: Some(Ready::Http {
            path: "/health".into(),
            status: 200,
            json_equals: BTreeMap::from([
                ("service".into(), "HarborAPI".into()),
                ("status".into(), "ok".into()),
            ]),
            timeout_ms: 1_000,
        }),
        ..task(TaskKind::Service, &args)
    }
}

/// 不由 DevDock 启动的演示服务。
struct Outsider(Child);

impl Outsider {
    fn listening_on(port: u16) -> Self {
        let mut child = Command::new(DEMO)
            .args(["demo", "-fast", "-listen", &format!("127.0.0.1:{port}")])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut line = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        assert!(line.contains("正在监听"), "{line}");
        Self(child)
    }
}

impl Drop for Outsider {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn answers(address: impl ToString) -> bool {
    let address: SocketAddr = address.to_string().parse().unwrap();
    TcpStream::connect_timeout(&address, Duration::from_secs(1)).is_ok()
}

fn local(port: u16) -> SocketAddr {
    ([127, 0, 0, 1], port).into()
}

fn code<T: std::fmt::Debug>(result: AppResult<T>) -> ErrorCode {
    result.unwrap_err().code
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_runs_until_the_preview_is_confirmed() {
    let harbor = Harbor::new().await;
    let port = free_port();
    let task = harbor.save("Harbor 演示服务", service(port, &[])).await;

    let preview = harbor.prepare(&task, None).await;
    assert_eq!(preview.blocker, None);
    assert!(
        preview
            .command
            .ends_with(&format!("demo -listen 127.0.0.1:{port}"))
    );
    assert_eq!(preview.args[2], format!("127.0.0.1:{port}"));
    assert_eq!(preview.cwd, harbor.project.key.as_str());
    let program = preview.program.unwrap();
    let installed = harbor.project.key.child("bin").child("harbor.exe");
    assert_eq!(program.path, installed.as_str());
    assert!(program.modified_ms.is_some());
    assert!(
        preview
            .environment
            .iter()
            .any(|name| name.eq_ignore_ascii_case("PATH"))
    );
    assert!(!preview.environment.iter().any(|name| name.contains('=')));
    assert!(!preview.familiar);
    assert!(harbor.app.active_runs().await.unwrap().is_empty());
    assert!(!answers(local(port)));

    let run = harbor
        .app
        .start_run(WINDOW, &preview.plan_id.unwrap())
        .await
        .unwrap();
    assert_eq!(
        (run.phase, run.listening),
        (Phase::Running, Some(PortSignal::Closed))
    );
    let ready = harbor.until_ready(&run.id).await;
    assert_eq!(ready.listening, Some(PortSignal::Owned));
    assert_eq!(ready.health, Some(Health::Passed));
    assert_eq!(ready.url, Some(format!("http://127.0.0.1:{port}/")));
    let active = harbor.app.active_runs().await.unwrap();
    assert_eq!(active, [ready]);

    let end = harbor.stop(&run.id).await.end.unwrap();
    assert_eq!((end.outcome, end.exit_code), (Outcome::Stopped, Some(0)));
    assert!(!answers(local(port)));
    assert!(harbor.app.active_runs().await.unwrap().is_empty());
    let view = harbor.view(&task).await;
    assert_eq!(view.history.len(), 1);
    assert_eq!(view.history[0].end, Some(end));
    assert_eq!(
        code(harbor.app.stop_run(&run.id, true).await),
        ErrorCode::RunFinished
    );

    // 内容没有变，下次可以只显示摘要，但仍然要确认。
    let again = harbor.prepare(&task, None).await;
    assert!(again.familiar && again.plan_id.is_some());
    assert!(!harbor.prepare(&task, Some(free_port())).await.familiar);
}

#[tokio::test(flavor = "multi_thread")]
async fn r1_a_double_click_starts_one_instance() {
    let harbor = Harbor::new().await;
    let port = free_port();
    let task = harbor.save("服务", service(port, &["-fast"])).await;
    let plan = harbor.prepare(&task, None).await.plan_id.unwrap();
    let (first, second) = tokio::join!(
        harbor.app.start_run(WINDOW, &plan),
        harbor.app.start_run(WINDOW, &plan)
    );
    let run = first.unwrap();
    assert_eq!(run.id, second.unwrap().id);

    // 从另一处再次打开预览，也只会指向正在进行的那次。
    let preview = harbor.prepare(&task, None).await;
    let running = Blocker::Running {
        run_id: run.id.clone(),
    };
    assert_eq!((preview.blocker, preview.plan_id), (Some(running), None));
    assert_eq!(harbor.view(&task).await.history.len(), 1);

    harbor.stop(&run.id).await;
    // 凭据只能启动一次。
    let reused = harbor.app.start_run(WINDOW, &plan).await.unwrap();
    assert_eq!((reused.id, reused.phase), (run.id, Phase::Ended));
}

#[tokio::test(flavor = "multi_thread")]
async fn r1_a_taken_port_is_explained_and_left_alone() {
    let harbor = Harbor::new().await;
    let port = free_port();
    let task = harbor.save("服务", service(port, &["-fast"])).await;
    let early = harbor.prepare(&task, None).await.plan_id.unwrap();

    let _outsider = Outsider::listening_on(port);
    // 预览之后端口才被占用，提交时也会发现。
    let refused = harbor.app.start_run(WINDOW, &early).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::PortBusy);
    assert!(harbor.view(&task).await.history.is_empty());

    let preview = harbor.prepare(&task, None).await;
    let Some(Blocker::PortBusy {
        occupant: Occupant::Program { name: Some(name) },
        suggestion: Some(other),
        ..
    }) = preview.blocker
    else {
        panic!("{:?}", preview.blocker);
    };
    assert!(name.starts_with("harbor-demo"), "{name}");
    assert!(preview.plan_id.is_none());

    let plan = harbor.prepare(&task, Some(other)).await.plan_id.unwrap();
    let run = harbor.app.start_run(WINDOW, &plan).await.unwrap();
    assert_eq!(harbor.until_ready(&run.id).await.port, Some(other));
    harbor.stop(&run.id).await;
    assert!(answers(local(port)), "外部程序应继续运行");
    // 换端口只对那一次有效。
    assert_eq!(harbor.view(&task).await.spec.unwrap().port, Some(port));
}

#[tokio::test(flavor = "multi_thread")]
async fn r1_the_same_answer_from_another_program_is_not_ready() {
    let harbor = Harbor::new().await;
    let (claimed, actual) = (free_port(), free_port());
    // 参数里写死了另一个端口，所以填写的端口上不会出现这个任务。
    let mut spec = service(claimed, &["-fast"]);
    spec.args[2] = format!("127.0.0.1:{actual}");
    let task = harbor.save("服务", spec).await;
    let run = harbor.run(&task).await;
    let _outsider = Outsider::listening_on(claimed);

    let failed = |frame: &RunFrame| {
        assert_ne!(frame.run.phase, Phase::Ready);
        frame.run.listening == Some(PortSignal::Foreign)
            && matches!(frame.run.health, Some(Health::Failed { .. }))
    };
    let seen = harbor.follow(&run.id, failed).await.run.unwrap();
    assert_eq!((seen.phase, seen.url), (Phase::Running, None));
    assert!(answers(local(actual)));

    // 参数里没有端口的位置，不能一键更换。
    let refused = harbor
        .app
        .prepare_run(WINDOW, &task, Some(free_port()))
        .await;
    assert_eq!(code(refused), ErrorCode::InvalidInput);
    harbor.stop(&run.id).await;
    assert!(answers(local(claimed)), "外部程序应继续运行");
}

#[tokio::test(flavor = "multi_thread")]
async fn tasks_do_not_take_each_others_ports() {
    let harbor = Harbor::new().await;
    let port = free_port();
    let first = harbor.save("甲", service(port, &["-fast"])).await;
    let second = harbor.save("乙", service(port, &["-fast"])).await;
    let run = harbor.run(&first).await;
    let preview = harbor.prepare(&second, None).await;
    let Some(Blocker::PortBusy { occupant, .. }) = preview.blocker else {
        panic!("{:?}", preview.blocker);
    };
    assert_eq!(occupant, Occupant::Task { name: "甲".into() });
    harbor.stop(&run.id).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn r2_children_end_with_the_task() {
    let harbor = Harbor::new().await;
    let port = free_port();
    let task = harbor
        .save("服务", service(port, &["-fast", "-child"]))
        .await;
    let run = harbor.run(&task).await;
    let started = harbor
        .follow(&run.id, |frame| {
            frame
                .log
                .lines
                .iter()
                .any(|line| line.text.contains("子进程正在监听"))
        })
        .await;
    let child = started.after("子进程正在监听 ").to_owned();
    assert!(answers(&child));

    // 子进程不理会停止请求，主进程退出后由 DevDock 一并结束。
    let ended = harbor.stop(&run.id).await;
    assert_eq!(ended.end.unwrap().outcome, Outcome::Stopped);
    assert_eq!(ended.leftovers.len(), 1, "{:?}", ended.leftovers);
    assert!(!answers(&child));
}

#[tokio::test(flavor = "multi_thread")]
async fn r2_unfinished_runs_become_interrupted_and_out_of_reach() {
    let harbor = Harbor::new().await;
    let port = free_port();
    let task = harbor.save("服务", service(port, &["-fast"])).await;
    let run = harbor.run(&task).await;
    harbor.until_ready(&run.id).await;

    // 相当于 DevDock 异常退出后重新打开。旧进程由系统回收，这里故意让它继续运行。
    let reopened = harbor.bench.open();
    assert_eq!(reopened.close_interrupted_runs().await.unwrap(), 1);
    assert_eq!(reopened.close_interrupted_runs().await.unwrap(), 0);
    let board = reopened.task_board(&harbor.project.id).await.unwrap();
    let end = board.tasks[0].history[0].end.clone().unwrap();
    assert_eq!((end.outcome, end.exit_code), (Outcome::Interrupted, None));
    assert!(board.tasks[0].run.is_none());
    for force in [false, true] {
        let refused = reopened.stop_run(&run.id, force).await;
        assert_eq!(code(refused), ErrorCode::RunFinished);
    }
    assert!(answers(local(port)), "旧记录不能用来结束进程");
    harbor.app.stop_all_runs().await;
    assert!(!answers(local(port)));
}

#[tokio::test(flavor = "multi_thread")]
async fn r3_a_flood_of_output_is_bounded_and_can_be_stopped() {
    let harbor = Harbor::new().await;
    let task = harbor.save("洪峰", task(TaskKind::Once, &["flood"])).await;
    let run = harbor.run(&task).await;
    // 界面处理得慢，中间的输出会被挤掉，但读到的始终是最近的内容。
    tokio::time::sleep(Duration::from_millis(500)).await;
    let flooded = harbor
        .follow(&run.id, |frame| {
            assert!(frame.log.lines.len() <= MAX_LINES);
            frame.log.missed > 0 && frame.log.lines.iter().any(|line| line.cut)
        })
        .await;
    assert!(flooded.lines.iter().all(|line| line.text.len() <= 8 * 1024));

    let asked = Instant::now();
    let ended = harbor.stop(&run.id).await;
    assert_eq!(ended.end.unwrap().outcome, Outcome::Stopped);
    assert!(asked.elapsed() < Duration::from_secs(10), "停止得太慢");
}

#[tokio::test(flavor = "multi_thread")]
async fn exit_codes_decide_how_a_task_ended() {
    let harbor = Harbor::new().await;
    let test = harbor.save("测试", task(TaskKind::Once, &["test"])).await;
    let run = harbor.run(&test).await;
    let ended = harbor.until_ended(&run.id).await;
    assert!(ended.lines.last().unwrap().text.contains("全部通过"));
    let end = ended.run.unwrap().end.unwrap();
    assert_eq!((end.outcome, end.exit_code), (Outcome::Succeeded, Some(0)));
    assert!(end.ended_ms >= run.started_ms);

    let failing = harbor
        .save("失败", task(TaskKind::Once, &["exit", "3"]))
        .await;
    let run = harbor.run(&failing).await;
    let end = harbor.until_ended(&run.id).await.run.unwrap().end.unwrap();
    assert_eq!((end.outcome, end.exit_code), (Outcome::Failed, Some(3)));

    // 服务自己退出，即使退出码为零也不正常。
    let service = harbor
        .save("服务", task(TaskKind::Service, &["exit", "0"]))
        .await;
    let run = harbor.run(&service).await;
    let end = harbor.until_ended(&run.id).await.run.unwrap().end.unwrap();
    assert_eq!(
        (end.outcome, end.error),
        (Outcome::Failed, Some(ErrorCode::ServiceExited))
    );

    let crash = harbor.save("崩溃", task(TaskKind::Once, &["crash"])).await;
    let run = harbor.run(&crash).await;
    let end = harbor.until_ended(&run.id).await.run.unwrap().end.unwrap();
    assert_eq!(end.outcome, Outcome::Failed);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unresponsive_program_ends_only_after_a_second_decision() {
    let harbor = Harbor::new().await;
    let port = free_port();
    let task = harbor
        .save("服务", service(port, &["-fast", "-stubborn"]))
        .await;
    let run = harbor.run(&task).await;
    harbor.until_ready(&run.id).await;

    harbor.app.stop_run(&run.id, false).await.unwrap();
    let view = harbor.view(&task).await.run.unwrap();
    assert_eq!(
        (view.phase, view.stopping),
        (Phase::Stopping, Some(Stopping::Unresponsive))
    );
    assert!(answers(local(port)));

    harbor.app.stop_run(&run.id, true).await.unwrap();
    let end = harbor.until_ended(&run.id).await.run.unwrap().end.unwrap();
    assert_eq!(end.outcome, Outcome::Stopped);
    assert!(!answers(local(port)));
}

#[tokio::test(flavor = "multi_thread")]
async fn anything_that_changed_after_the_preview_needs_another_look() {
    let harbor = Harbor::new().await;
    let id = harbor.save("测试", task(TaskKind::Once, &["test"])).await;
    let plan = async || harbor.prepare(&id, None).await.plan_id.unwrap();
    let start = async |holder: &str, plan| harbor.app.start_run(holder, &plan).await;

    assert_eq!(
        code(start("other", plan().await).await),
        ErrorCode::PlanChanged
    );

    let old = plan().await;
    harbor.bench.advance(Duration::from_secs(6 * 60));
    assert_eq!(code(start(WINDOW, old).await), ErrorCode::PlanChanged);

    // 系统时间往回调过，说不清过了多久，不能让它一直有效。
    let old = plan().await;
    harbor.bench.turn_back(Duration::from_secs(60 * 60));
    assert_eq!(code(start(WINDOW, old).await), ErrorCode::PlanChanged);

    let old = plan().await;
    plan().await;
    assert_eq!(code(start(WINDOW, old).await), ErrorCode::PlanChanged);

    let before_edit = plan().await;
    let seen = TaskSeen {
        id: id.clone(),
        revision: 1,
    };
    let edited = TaskDraft {
        seen: Some(seen),
        ..harbor.draft("测试", task(TaskKind::Once, &["exit", "0"]))
    };
    harbor.app.save_task(edited.clone()).await.unwrap();
    assert_eq!(
        code(start(WINDOW, before_edit).await),
        ErrorCode::PlanChanged
    );
    // 另一处拿着旧版本号，不能覆盖刚才的修改。
    assert_eq!(code(harbor.app.save_task(edited).await), ErrorCode::Stale);

    let before_build = plan().await;
    let program = harbor.dir().join(PROGRAM);
    std::fs::OpenOptions::new()
        .append(true)
        .open(&program)
        .and_then(|mut file| std::io::Write::write_all(&mut file, b"\n"))
        .unwrap();
    assert_eq!(
        code(start(WINDOW, before_build).await),
        ErrorCode::PlanChanged
    );

    let before_move = plan().await;
    std::fs::rename(harbor.dir(), harbor.bench.work().join("Harbor2")).unwrap();
    assert_eq!(
        code(start(WINDOW, before_move).await),
        ErrorCode::PathMissing
    );
    assert!(harbor.view(&id).await.history.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn missing_programs_and_unknown_tools_are_told_apart() {
    let harbor = Harbor::new().await;
    std::fs::remove_file(harbor.dir().join(PROGRAM)).unwrap();
    let built = harbor
        .save("构建结果", task(TaskKind::Once, &["test"]))
        .await;
    let preview = harbor.prepare(&built, None).await;
    let missing = Blocker::NotBuilt {
        path: PROGRAM.into(),
    };
    assert_eq!((preview.blocker, preview.plan_id), (Some(missing), None));

    let tool = |name: &str| {
        let program = Program::Tool { name: name.into() };
        TaskSpec::new(TaskKind::Once, program, vec!["--version".into()])
    };
    let unknown = harbor
        .save("没有的工具", tool("devdock-no-such-tool"))
        .await;
    let preview = harbor.prepare(&unknown, None).await;
    let Some(Blocker::UnknownTool { found: None, .. }) = preview.blocker else {
        panic!("{:?}", preview.blocker);
    };
    let refused = harbor.app.use_found_tool("devdock-no-such-tool").await;
    assert_eq!(code(refused), ErrorCode::ProgramMissing);

    // PATH 里有 Git，但仍要用户确认一次。
    let git = harbor.save("Git 版本", tool("git")).await;
    let preview = harbor.prepare(&git, None).await;
    let Some(Blocker::UnknownTool {
        found: Some(found), ..
    }) = preview.blocker
    else {
        panic!("{:?}", preview.blocker);
    };
    harbor.app.use_found_tool("git").await.unwrap();
    let preview = harbor.prepare(&git, None).await;
    assert_eq!(preview.program.unwrap().path, found);
    let run = harbor
        .app
        .start_run(WINDOW, &preview.plan_id.unwrap())
        .await
        .unwrap();
    let ended = harbor.until_ended(&run.id).await;
    assert!(ended.after("git version").starts_with('2'));
}

#[tokio::test(flavor = "multi_thread")]
async fn files_that_cannot_run_leave_a_failed_record() {
    let harbor = Harbor::new().await;
    let program = harbor.dir().join(PROGRAM);
    std::fs::write(&program, "不是程序").unwrap();
    let id = harbor.save("坏文件", task(TaskKind::Once, &[])).await;
    let plan = harbor.prepare(&id, None).await.plan_id.unwrap();
    let refused = harbor.app.start_run(WINDOW, &plan).await;
    assert_eq!(code(refused), ErrorCode::LaunchFailed);
    let view = harbor.view(&id).await;
    let end = view.history[0].end.clone().unwrap();
    assert_eq!(
        (end.outcome, end.error),
        (Outcome::Failed, Some(ErrorCode::LaunchFailed))
    );
    assert!(view.run.is_none());

    let script = harbor.dir().join("build.cmd");
    std::fs::write(&script, "@echo off\r\n").unwrap();
    let mut spec = task(TaskKind::Once, &[]);
    spec.program = Program::Worktree {
        path: "build.cmd".into(),
    };
    let id = harbor.save("脚本", spec).await;
    if cfg!(windows) {
        let refused = harbor.app.prepare_run(WINDOW, &id, None).await;
        assert_eq!(code(refused), ErrorCode::InvalidInput);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_running_service_keeps_the_check_it_started_with() {
    let harbor = Harbor::new().await;
    let port = free_port();
    let spec = service(port, &["-fast"]);
    let started_with = spec.ready.clone();
    let id = harbor.save("服务", spec.clone()).await;
    let run = harbor.run(&id).await;
    let ready = harbor.until_ready(&run.id).await;
    assert_eq!((&ready.ready, ready.revision), (&started_with, 1));

    // 运行期间改成一个不存在的地址，类型和端口也一起改掉。
    let Some(Ready::Http { status, .. }) = &started_with else {
        unreachable!()
    };
    let changed = Ready::Http {
        path: "/other".into(),
        status: *status,
        json_equals: BTreeMap::new(),
        timeout_ms: 1_000,
    };
    let other = free_port();
    let seen = Some(TaskSeen {
        id: id.clone(),
        revision: 1,
    });
    let edited = TaskSpec {
        port: Some(other),
        ready: Some(changed.clone()),
        ..spec
    };
    let draft = harbor.draft("服务", edited);
    harbor
        .app
        .save_task(TaskDraft { seen, ..draft })
        .await
        .unwrap();
    // 等过一轮新的检查，结论仍然属于启动时的那个地址。
    tokio::time::sleep(Duration::from_secs(4)).await;
    let view = harbor.view(&id).await;
    assert_eq!(view.revision, 2);
    assert_eq!(view.spec.unwrap().ready.as_ref(), Some(&changed));
    let still = view.run.unwrap();
    assert_eq!((&still.ready, still.revision), (&started_with, 1));
    assert_eq!((still.phase, still.port), (Phase::Ready, Some(port)));
    assert_eq!(still.health, Some(Health::Passed));
    harbor.stop(&run.id).await;

    // 下次启动才用新的。演示程序没有这个地址，所以不会就绪。
    let run = harbor.run(&id).await;
    assert_eq!((&run.ready, run.port), (&Some(changed), Some(other)));
    let failed = harbor.follow(&run.id, |frame| {
        matches!(frame.run.health, Some(Health::Failed { .. }))
    });
    assert_eq!(failed.await.run.unwrap().phase, Phase::Running);
    harbor.stop(&run.id).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_start_does_not_borrow_the_earlier_output() {
    let harbor = Harbor::new().await;
    let id = harbor.save("测试", task(TaskKind::Once, &["test"])).await;
    let first = harbor.run(&id).await;
    harbor.until_ended(&first.id).await;
    let view = harbor.view(&id).await;
    assert_eq!(view.run.unwrap().id, first.id);
    assert!(view.history[0].has_output);

    let program = harbor.dir().join(PROGRAM);
    let good = harbor.bench.outside("harbor.exe");
    std::fs::rename(&program, &good).unwrap();
    std::fs::write(&program, "不是程序").unwrap();
    let plan = harbor.prepare(&id, None).await.plan_id.unwrap();
    let refused = harbor.app.start_run(WINDOW, &plan).await;
    assert_eq!(code(refused), ErrorCode::LaunchFailed);
    let view = harbor.view(&id).await;
    assert!(view.run.is_none(), "{:?}", view.run);
    let outputs: Vec<_> = view.history.iter().map(|run| run.has_output).collect();
    assert_eq!(outputs, [false, true]);
    // 以前的输出还能从它自己的那条记录里看。
    assert_eq!(view.history[1].id, first.id);
    let earlier = harbor.until_ended(&view.history[1].id).await;
    assert!(earlier.lines.last().unwrap().text.contains("全部通过"));

    // 再次成功启动之后，只保留最新的一份。
    std::fs::rename(&good, &program).unwrap();
    let again = harbor.run(&id).await;
    harbor.until_ended(&again.id).await;
    let view = harbor.view(&id).await;
    assert_eq!(view.run.unwrap().id, again.id);
    let outputs: Vec<_> = view.history.iter().map(|run| run.has_output).collect();
    assert_eq!(outputs, [true, false, false]);
    let gone = harbor.app.watch_run(&first.id, 0, 0).await;
    assert_eq!(code(gone), ErrorCode::RunFinished);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_result_that_cannot_be_saved_yet_is_shown_and_saved_later() {
    let harbor = Harbor::new().await;
    let id = harbor.save("洪峰", task(TaskKind::Once, &["flood"])).await;
    let run = harbor.run(&id).await;
    let lock = harbor.lock();
    harbor.app.stop_run(&run.id, true).await.unwrap();
    let ended = harbor.until_ended(&run.id).await.run.unwrap();
    assert_eq!(ended.end.as_ref().unwrap().outcome, Outcome::Stopped);

    // 数据库里还没有结果，页面显示的仍是真实情况。
    assert_eq!(harbor.stored_outcome(&run.id), None);
    let view = harbor.view(&id).await;
    assert_eq!(view.history[0].end, ended.end);
    assert_eq!(view.run, Some(ended));
    assert!(harbor.app.active_runs().await.unwrap().is_empty());
    // 需要写入的操作如实说明原因，不能说成仍在运行。
    for refused in [
        harbor.app.delete_task(&id).await,
        harbor.app.remove_root(&harbor.root).await,
    ] {
        let error = refused.unwrap_err();
        assert_eq!(
            (error.code, error.retryable),
            (ErrorCode::StoreFailed, true)
        );
        assert!(error.message.contains("还没有写进历史记录"), "{error}");
    }

    // 放开之后不需要任何操作，后台会自己补上。
    lock.execute_batch("ROLLBACK").unwrap();
    let deadline = Instant::now() + PATIENCE;
    while harbor.stored_outcome(&run.id).is_none() {
        assert!(Instant::now() < deadline, "一直没有补写");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(harbor.stored_outcome(&run.id).unwrap(), "stopped");
    harbor.app.delete_task(&id).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn quitting_saves_results_that_are_still_waiting() {
    let harbor = Harbor::new().await;
    let id = harbor.save("洪峰", task(TaskKind::Once, &["flood"])).await;
    let run = harbor.run(&id).await;
    let lock = harbor.lock();
    harbor.app.stop_run(&run.id, true).await.unwrap();
    harbor.until_ended(&run.id).await;
    assert_eq!(harbor.stored_outcome(&run.id), None);
    lock.execute_batch("ROLLBACK").unwrap();
    harbor.app.stop_all_runs().await;
    assert_eq!(harbor.stored_outcome(&run.id).unwrap(), "stopped");
    assert_eq!(harbor.app.close_interrupted_runs().await.unwrap(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_service_that_only_speaks_ipv6_becomes_ready() {
    if let Err(error) = TcpListener::bind("[::1]:0") {
        // 自动检查的机器都有 IPv6，在那里跳过就等于没有测。
        assert!(std::env::var_os("CI").is_none(), "没有 IPv6：{error}");
        eprintln!("这台机器没有 IPv6，跳过：{error}");
        return;
    }
    let harbor = Harbor::new().await;
    // 监听 [::] 时，Windows 上只接受 IPv6，Linux 上两种都接受。
    for (listen, url) in [("[::1]", Some("[::1]")), ("[::]", None)] {
        let port = free_port();
        let mut spec = service(port, &["-fast"]);
        spec.args[2] = format!("{listen}:{{port}}");
        let id = harbor.save(listen, spec).await;
        let run = harbor.run(&id).await;
        let ready = harbor.until_ready(&run.id).await;
        assert_eq!(ready.listening, Some(PortSignal::Owned), "{listen}");
        let shown = ready.url.unwrap();
        if let Some(host) = url {
            assert_eq!(shown, format!("http://{host}:{port}/"));
        }
        // 已经就绪之后也不会反复变回未就绪。
        tokio::time::sleep(Duration::from_secs(4)).await;
        assert_eq!(harbor.view(&id).await.run.unwrap().phase, Phase::Ready);
        harbor.stop(&run.id).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn running_tasks_and_their_workspace_cannot_be_removed() {
    let harbor = Harbor::new().await;
    let port = free_port();
    let task = harbor.save("服务", service(port, &["-fast"])).await;
    let usage = harbor.app.root_usage(&harbor.root).await.unwrap();
    assert_eq!((usage.projects, usage.tasks), (1, 1));
    let run = harbor.run(&task).await;
    assert_eq!(
        code(harbor.app.delete_task(&task).await),
        ErrorCode::RunActive
    );
    assert_eq!(
        code(harbor.app.remove_root(&harbor.root).await),
        ErrorCode::RunActive
    );
    harbor.stop(&run.id).await;
    harbor.app.remove_root(&harbor.root).await.unwrap();
    assert_eq!(
        code(harbor.app.prepare_run(WINDOW, &task, None).await),
        ErrorCode::NotFound
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn quitting_stops_everything_and_accepts_no_new_runs() {
    let harbor = Harbor::new().await;
    let (first, second) = (free_port(), free_port());
    let gentle = harbor.save("服务", service(first, &["-fast"])).await;
    let stubborn = harbor
        .save("固执的服务", service(second, &["-fast", "-stubborn"]))
        .await;
    let runs = [harbor.run(&gentle).await, harbor.run(&stubborn).await];
    for run in &runs {
        harbor.until_ready(&run.id).await;
    }
    let plan = harbor.save("测试", task(TaskKind::Once, &["test"])).await;
    let plan = harbor.prepare(&plan, None).await.plan_id.unwrap();

    harbor.app.stop_all_runs().await;
    assert!(!answers(local(first)) && !answers(local(second)));
    for task in [&gentle, &stubborn] {
        let end = harbor.view(task).await.history[0].end.clone().unwrap();
        assert_eq!(end.outcome, Outcome::Stopped);
    }
    let refused = harbor.app.start_run(WINDOW, &plan).await;
    assert_eq!(code(refused), ErrorCode::Cancelled);
}

#[tokio::test(flavor = "multi_thread")]
async fn sample_tasks_run_and_meet_on_the_same_port() {
    let harbor = Harbor::sample().await;
    let board = harbor.app.task_board(&harbor.project.id).await.unwrap();
    let names: Vec<_> = board.tasks.iter().map(|task| &task.name[..]).collect();
    assert_eq!(names, ["演示服务", "演示服务（启动较慢）", "运行测试"]);
    let [fast, slow, test] = &board.tasks[..] else {
        unreachable!()
    };
    let port = |task: &TaskView| task.spec.as_ref().unwrap().port;
    assert_eq!(port(fast), port(slow));

    // 样例的端口在测试机器上可能有别的用途，所以换一个。
    let port = free_port();
    let plan = harbor.prepare(&fast.id, Some(port)).await.plan_id.unwrap();
    let first = harbor.app.start_run(WINDOW, &plan).await.unwrap();
    harbor.until_ready(&first.id).await;
    let conflict = harbor.prepare(&slow.id, Some(port)).await.blocker;
    let Some(Blocker::PortBusy {
        suggestion: Some(other),
        ..
    }) = conflict
    else {
        panic!("{conflict:?}");
    };
    let plan = harbor.prepare(&slow.id, Some(other)).await.plan_id.unwrap();
    let second = harbor.app.start_run(WINDOW, &plan).await.unwrap();
    harbor.until_ready(&second.id).await;
    harbor.stop(&first.id).await;
    harbor.stop(&second.id).await;

    let run = harbor.run(&test.id).await;
    let end = harbor.until_ended(&run.id).await.run.unwrap().end.unwrap();
    assert_eq!(end.outcome, Outcome::Succeeded);
    let tree = &harbor.app.worktrees(&harbor.project.id).await.unwrap()[0];
    let changes = harbor.app.local_changes(&harbor.project.id, &tree.id);
    assert_eq!(changes.await.unwrap().summary.files, 0, "构建结果不算改动");
}

#[tokio::test]
async fn templates_are_suggested_but_never_added() {
    let harbor = Harbor::new().await;
    let board = async |project: &ProjectId| harbor.app.task_board(project).await.unwrap();
    let found = board(&harbor.project.id).await;
    assert!(found.tasks.is_empty());
    let suggestion = &found.suggestions[0];
    assert_eq!(
        (&suggestion.command[..], &suggestion.evidence[..]),
        ("go test ./...", "go.mod")
    );
    harbor.save(&suggestion.name, suggestion.spec.clone()).await;
    assert!(board(&harbor.project.id).await.suggestions.is_empty());

    let web = harbor.bench.folder("Web", &[]);
    let manifest = r#"{"name": "web", "scripts": {"dev": "vite", "build": "vite build"}}"#;
    std::fs::write(web.join("package.json"), manifest).unwrap();
    scan(&harbor.app, &harbor.root).await;
    let web = project_at(&harbor.app, "Web").await;
    assert_eq!(board(&web.id).await.scripts, ["build", "dev"]);
}

#[tokio::test]
async fn templates_are_checked_before_they_are_saved() {
    let harbor = Harbor::new().await;
    let refuse = async |draft| code(harbor.app.save_task(draft).await);
    let mut outside = harbor.draft("越界", task(TaskKind::Once, &[]));
    outside.spec.cwd = "../别处".into();
    assert_eq!(refuse(outside).await, ErrorCode::InvalidInput);
    let nameless = harbor.draft("  ", task(TaskKind::Once, &[]));
    assert_eq!(refuse(nameless).await, ErrorCode::InvalidInput);

    // 只改名称也算新版本，什么都没改就不算。
    let id = harbor.save("测试", task(TaskKind::Once, &["test"])).await;
    for (name, revision) in [("测试", 1), ("全部测试", 2)] {
        let seen = Some(TaskSeen {
            id: id.clone(),
            revision: 1,
        });
        let draft = harbor.draft(name, task(TaskKind::Once, &["test"]));
        harbor
            .app
            .save_task(TaskDraft { seen, ..draft })
            .await
            .unwrap();
        assert_eq!(harbor.view(&id).await.revision, revision);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn b1_a_bookmark_remembers_which_version_of_the_task_it_saw() {
    let harbor = Harbor::new().await;
    let id = harbor.save("测试", task(TaskKind::Once, &["test"])).await;
    let saved = harbor
        .app
        .save_bookmark(BookmarkDraft {
            id: None,
            project_id: harbor.project.id.clone(),
            worktree_id: None,
            material_id: None,
            file: None,
            task_id: Some(id.clone()),
            note: "再跑一遍".into(),
        })
        .await
        .unwrap();
    assert_eq!(saved.task.as_deref(), Some("测试"));

    let seen = Some(TaskSeen {
        id: id.clone(),
        revision: 1,
    });
    let draft = harbor.draft("测试", task(TaskKind::Once, &["exit", "1"]));
    harbor
        .app
        .save_task(TaskDraft { seen, ..draft })
        .await
        .unwrap();
    let plan = harbor.app.preview_resume(&saved.id).await.unwrap();
    let task = plan.task.unwrap();
    assert_eq!(
        (task.saved_revision, task.current_revision, task.moved),
        (1, 2, false)
    );
    assert!(
        harbor.view(&id).await.history.is_empty(),
        "恢复不会启动任务"
    );

    harbor.app.delete_task(&id).await.unwrap();
    let plan = harbor.app.preview_resume(&saved.id).await.unwrap();
    assert!(plan.task.is_none());
    assert_eq!(plan.bookmark.note, "再跑一遍");
}

#[tokio::test]
async fn b1_a_task_made_before_permission_belongs_to_the_main_worktree() {
    let bench = Bench::new();
    let repo = bench.repo("App");
    repo.commit("一", &[("a.txt", "1\n")]);
    repo.detached_worktree(&bench.work().join("App-old"));
    let app = bench.open();
    let root = add_root(&app, &bench.work()).await;
    scan(&app, &root).await;
    let project = project_at(&app, "App").await.id;

    let draft = |name: &str, worktree_id| TaskDraft {
        seen: None,
        project_id: project.clone(),
        worktree_id,
        name: name.into(),
        spec: task(TaskKind::Once, &["test"]),
    };
    let bookmark = |worktree_id, task_id: &TaskId| BookmarkDraft {
        id: None,
        project_id: project.clone(),
        worktree_id,
        material_id: None,
        file: None,
        task_id: Some(task_id.clone()),
        note: String::new(),
    };
    // 许可 Git 查询之前还没有工作树，任务和书签都绑定在项目上。
    let early = app.save_task(draft("许可之前", None)).await.unwrap();
    let old_mark = app.save_bookmark(bookmark(None, &early)).await.unwrap();
    app.set_git_access(&project, true).await.unwrap();
    let trees = app.worktrees(&project).await.unwrap();
    let id = |name: &str| {
        let mut found = trees.iter().filter(|tree| tree.key.name() == name);
        found.next().unwrap().id.clone()
    };
    let (main, linked) = (id("App"), id("App-old"));
    let late = app
        .save_task(draft("许可之后", Some(main.clone())))
        .await
        .unwrap();

    // 两种记法说的是同一个目录，怎样搭配都可以保存，恢复时也不会说它换了位置。
    let mut marks = vec![old_mark.id];
    for (place, task) in [
        (Some(main.clone()), &early),
        (Some(main.clone()), &late),
        (None, &early),
        (None, &late),
    ] {
        let saved = app.save_bookmark(bookmark(place, task)).await.unwrap();
        assert_eq!(saved.task_id.as_ref(), Some(task));
        marks.push(saved.id);
    }
    for mark in &marks {
        let plan = app.preview_resume(mark).await.unwrap();
        assert!(!plan.task.unwrap().moved);
    }

    // 另一个工作树是另一个目录。
    for task in [&early, &late] {
        let refused = app
            .save_bookmark(bookmark(Some(linked.clone()), task))
            .await;
        assert_eq!(code(refused), ErrorCode::InvalidInput);
    }
    // 任务真的改绑到别处之后，恢复时要说出来。
    let seen = Some(TaskSeen {
        id: early.clone(),
        revision: 1,
    });
    let moved = TaskDraft {
        seen,
        ..draft("许可之前", Some(linked))
    };
    app.save_task(moved).await.unwrap();
    for (mark, moved) in marks.iter().zip([true, true, false, true, false]) {
        let plan = app.preview_resume(mark).await.unwrap();
        assert_eq!(plan.task.unwrap().moved, moved);
    }
}
