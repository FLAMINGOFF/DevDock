//! 打开旧版本留下的数据文件，然后照常使用。
//!
//! 数据的形状和契约测试 `tests/test_schema.py` 一致，路径换成真实存在的目录。

mod support;

use std::sync::Arc;

use devdock_core::ErrorCode;
use devdock_core::adapters::fs::locate;
use devdock_core::app::{Blocker, TaskDraft, TaskSeen};
use devdock_core::domain::ids::{BookmarkId, TaskId};
use devdock_core::domain::material::LinkState;
use devdock_core::domain::oid::Oid;
use devdock_core::domain::run::Outcome;
use devdock_core::domain::task::{Program, TaskKind, TaskSpec};
use rusqlite::{Connection, params};
use support::*;

const WINDOW: &str = "main";

/// 第 1 版的数据文件，里面有一个仓库、三份资料、一个书签和一次没有结束的运行。
///
/// 任务的内容是契约测试里的 `{}`，现在的程序不认识它。
fn v1_file(bench: &Bench, head: &Oid) {
    let work = locate(&bench.work()).unwrap();
    let key = |name: &str| work.child(name).as_str().to_owned();

    let connection = Connection::open(bench.database()).unwrap();
    connection
        .execute_batch(include_str!("../../docs/schema.sql"))
        .unwrap();
    let run = |sql: &str, values: &[&dyn rusqlite::ToSql]| {
        connection.execute(sql, values).unwrap();
    };
    let app = key("App");
    run(
        "INSERT INTO roots VALUES ('root', ?1, ?1)",
        params![work.as_str()],
    );
    run(
        "INSERT INTO projects (id, root_id, path_key, display_path, name)
         VALUES ('app', 'root', ?1, ?1, '我的项目')",
        params![app],
    );
    let store = work.child("App").child(".git");
    run(
        "INSERT INTO repositories VALUES ('repo', 'app', ?1)",
        params![store.as_str()],
    );
    run(
        "INSERT INTO worktrees VALUES ('tree', 'app', ?1, ?1, 'main', ?2, 1)",
        params![app, head.as_str()],
    );
    for (id, name, hint, oid, state) in [
        ("first", "App-review", short(head), Some(head), "confirmed"),
        ("ignored", "App-old", short(head), Some(head), "ignored"),
        ("pending", "App-20250102", "20250102", None, "candidate"),
    ] {
        run(
            "INSERT INTO materials VALUES (?1, 'root', ?2, ?2)",
            params![id, key(name)],
        );
        run(
            "INSERT INTO material_links VALUES (?1, 'app', ?2, ?3, ?4)",
            params![id, hint, oid.map(Oid::as_str), state],
        );
    }
    for (id, spec) in [("demo", "{}"), ("other", r#"{"cmd": "npm start"}"#)] {
        run(
            "INSERT INTO tasks VALUES (?1, 'app', 'tree', '演示', ?2, 1)",
            params![id, spec],
        );
    }
    run(
        "INSERT INTO runs (id, project_id, task_id, task_revision, task_name, worktree_id,
           cwd_display_path, started_ms) VALUES ('run', 'app', 'demo', 1, '演示', 'tree', ?1, 3)",
        params![app],
    );
    run(
        "INSERT INTO bookmarks (id, project_id, worktree_id, cwd_display_path, material_id,
           material_display_path, material_oid, material_relpath, task_id, task_revision,
           head_oid, note, saved_ms)
         VALUES ('mark', 'app', 'tree', ?1, 'first', ?2, ?3, '报告.md', 'demo', 1, ?3,
           '接着核对', 2)",
        params![app, key("App-review"), head.as_str()],
    );
}

fn stored_spec(bench: &Bench, task: &str) -> String {
    let connection = Connection::open(bench.database()).unwrap();
    let sql = "SELECT spec_json FROM tasks WHERE id = ?1";
    connection.query_row(sql, [task], |row| row.get(0)).unwrap()
}

#[tokio::test]
async fn a_v1_file_with_tasks_nobody_understands_stays_usable() {
    let bench = Bench::new();
    let repo = bench.repo("App");
    let head = repo.commit("一", &[("a.txt", "1\n")]);
    for name in ["App-review", "App-old", "App-20250102"] {
        bench.folder(name, &["报告.md"]);
    }
    v1_file(&bench, &head);

    let app = Arc::new(bench.open());
    assert_eq!(app.close_interrupted_runs().await.unwrap(), 1);
    let overview = app.overview().await.unwrap();
    assert_eq!(overview.projects.len(), 1);
    assert_eq!(overview.projects[0].name, "我的项目");
    assert_eq!(overview.bookmarks.len(), 1);
    assert_eq!(overview.bookmarks[0].task.as_deref(), Some("演示"));

    // 任务页照常打开，说明哪里不对，并给出原文。
    let project = overview.projects[0].id.clone();
    let board = app.task_board(&project).await.unwrap();
    assert_eq!(board.tasks.len(), 2);
    for (view, stored) in board.tasks.iter().zip(["{}", r#"{"cmd": "npm start"}"#]) {
        let broken = view.broken.as_ref().unwrap();
        assert_eq!((&view.spec, &broken.stored[..]), (&None, stored));
        assert!(broken.reason.ends_with('。'), "{}", broken.reason);
        assert_eq!(view.command, "");
        assert_eq!(view.revision, 1);
    }
    let history = &board.tasks[0].history;
    assert_eq!(history.len(), 1);
    assert_eq!(
        history[0].end.as_ref().unwrap().outcome,
        Outcome::Interrupted
    );

    // 书签照常核对，但不认识的任务不能运行。
    let mark = BookmarkId::from("mark".to_owned());
    let plan = app.preview_resume(&mark).await.unwrap();
    let task = plan.task.unwrap();
    assert_eq!((&task.name[..], task.moved), ("演示", false));
    assert_eq!(plan.material.unwrap().file_present, Some(true));
    let demo = TaskId::from("demo".to_owned());
    let refused = app.prepare_run(WINDOW, &demo, None).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::InvalidInput);

    // 重扫不改变用户在旧版本里做过的选择，也不收回手工添加的资料。
    let root = overview.roots[0].id.clone();
    scan(&app, &root).await;
    for (name, state, manual) in [
        ("App-review", LinkState::Confirmed, false),
        ("App-old", LinkState::Ignored, false),
        ("App-20250102", LinkState::Candidate, true),
    ] {
        let link = material(&app, &project, name).await;
        assert_eq!((link.state, link.manual), (state, manual), "{name}");
    }

    // 到这里为止，原来的内容一个字也没有改。
    assert_eq!(stored_spec(&bench, "demo"), "{}");
    let draft = TaskDraft {
        seen: Some(TaskSeen {
            id: demo.clone(),
            revision: 1,
        }),
        project_id: project.clone(),
        worktree_id: board.tasks[0].worktree_id.clone(),
        name: "演示".into(),
        spec: TaskSpec::new(
            TaskKind::Once,
            Program::Worktree {
                path: "bin/demo.exe".into(),
            },
            Vec::new(),
        ),
    };
    app.save_task(draft).await.unwrap();
    let board = app.task_board(&project).await.unwrap();
    let fixed = &board.tasks[0];
    assert!(fixed.broken.is_none() && fixed.spec.is_some());
    assert_eq!((fixed.revision, fixed.history.len()), (2, 1));
    let preview = app.prepare_run(WINDOW, &demo, None).await.unwrap();
    assert!(matches!(preview.blocker, Some(Blocker::NotBuilt { .. })));

    // 不需要的可以直接删掉。
    let other = TaskId::from("other".to_owned());
    app.delete_task(&other).await.unwrap();
    let board = app.task_board(&project).await.unwrap();
    assert_eq!(board.tasks.len(), 1);
}

#[tokio::test]
async fn the_workspace_of_a_v1_file_can_be_removed() {
    let bench = Bench::new();
    let repo = bench.repo("App");
    let head = repo.commit("一", &[("a.txt", "1\n")]);
    v1_file(&bench, &head);
    let app = bench.open();
    app.close_interrupted_runs().await.unwrap();
    let root = app.roots().await.unwrap().remove(0).id;
    let usage = app.root_usage(&root).await.unwrap();
    assert_eq!((usage.projects, usage.tasks, usage.bookmarks), (1, 2, 1));
    app.remove_root(&root).await.unwrap();
    assert!(app.projects().await.unwrap().is_empty());
    assert!(repo.dir.join("a.txt").exists());
}
