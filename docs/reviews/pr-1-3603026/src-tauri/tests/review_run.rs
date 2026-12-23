//! PR #1 M2 regression probes. All data lives in a fresh Bench.

mod support;

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use devdock_core::app::{RunView, TaskDraft};
use devdock_core::domain::ids::{ProjectId, RunId, TaskId};
use devdock_core::domain::run::Outcome;
use devdock_core::domain::task::{Program, TaskKind, TaskSpec};
use devdock_core::{App, AppResult, ErrorCode};
use support::{Bench, add_root, project_at, scan};

async fn setup(bench: &Bench, arg: &str) -> (Arc<App>, ProjectId, TaskId) {
    bench.folder("Harbor", &["go.mod"]);
    let app = Arc::new(bench.open());
    let root = add_root(&app, &bench.work()).await;
    scan(&app, &root).await;
    let project = project_at(&app, "Harbor").await.id;
    app.set_tool("demo", Path::new(env!("CARGO_BIN_EXE_harbor-demo")))
        .await
        .unwrap();
    let program = Program::Tool {
        name: "demo".into(),
    };
    let task = app
        .save_task(TaskDraft {
            seen: None,
            project_id: project.clone(),
            worktree_id: None,
            name: "review".into(),
            spec: TaskSpec::new(TaskKind::Once, program, vec![arg.into()]),
        })
        .await
        .unwrap();
    (app, project, task)
}

async fn start(app: &Arc<App>, task: &TaskId) -> AppResult<RunView> {
    let preview = app.prepare_run("main", task, None).await?;
    assert_eq!(preview.blocker, None);
    app.start_run("main", &preview.plan_id.unwrap()).await
}

async fn ended(app: &App, run: &RunId) -> RunView {
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let frame = app.watch_run(run, 0, 0).await.unwrap();
            if frame.run.end.is_some() {
                return frame.run;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the process should have ended")
}

#[tokio::test(flavor = "multi_thread")]
async fn failed_relaunch_cannot_show_the_previous_success_log() {
    let bench = Bench::new();
    let (app, project, task) = setup(&bench, "test").await;
    let first = start(&app, &task).await.unwrap();
    let outcome = ended(&app, &first.id).await.end.unwrap().outcome;
    assert_eq!(outcome, Outcome::Succeeded);
    let log = app.watch_run(&first.id, 0, 0).await.unwrap().log;
    assert!(log.lines.iter().any(|line| line.text.contains("全部通过")));

    // Keep the same task, but point the tool at a file Windows cannot launch.
    let invalid = bench.work().join("Harbor").join("invalid.exe");
    std::fs::write(&invalid, b"not a program").unwrap();
    app.set_tool("demo", &invalid).await.unwrap();
    let failure = start(&app, &task).await.unwrap_err();
    assert_eq!(failure.code, ErrorCode::LaunchFailed);
    let board = app.task_board(&project).await.unwrap();
    let view = &board.tasks[0];
    assert_eq!(view.history.len(), 2);
    let newest = &view.history[0];
    assert_eq!(
        newest.end.as_ref().unwrap().error,
        Some(ErrorCode::LaunchFailed)
    );
    assert_eq!(view.history[1].id, first.id);
    assert!(
        view.run.as_ref().is_none_or(|run| run.id == newest.id),
        "newest failed launch {:?} is paired with the previous success log {:?}",
        newest.id,
        view.run.as_ref().map(|run| &run.id)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn transient_writer_lock_cannot_leave_a_finished_task_undeletable() {
    let bench = Bench::new();
    let (app, project, task) = setup(&bench, "flood").await;
    let run = start(&app, &task).await.unwrap();
    let lock = rusqlite::Connection::open(bench.database()).unwrap();
    lock.execute_batch("BEGIN IMMEDIATE").unwrap();
    app.stop_run(&run.id, true).await.unwrap();
    let stopped = ended(&app, &run.id).await;
    lock.execute_batch("ROLLBACK").unwrap();
    drop(lock);
    assert_eq!(stopped.end.as_ref().unwrap().outcome, Outcome::Stopped);
    assert!(app.active_runs().await.unwrap().is_empty());
    let board = app.task_board(&project).await.unwrap();
    let record = &board.tasks[0].history[0];
    assert_eq!(record.id, run.id);
    let deleted = app.delete_task(&task).await;
    assert!(
        deleted.is_ok(),
        "writer lock released and task stopped, but history end={:?} and delete_task={deleted:?}",
        record.end
    );
}
