//! 系统时间被往回调之后，先后仍按实际发生的次序。时间只用来显示。

mod support;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use devdock_core::App;
use devdock_core::adapters::sqlite::{NewRun, ProjectStore};
use devdock_core::app::{BookmarkDraft, TaskDraft};
use devdock_core::domain::ids::{BookmarkId, ProjectId, RunId, TaskId};
use devdock_core::domain::oid::Oid;
use devdock_core::domain::run::{Outcome, RunEnd};
use devdock_core::domain::task::{Program, TaskKind, TaskSpec};
use support::*;

/// 每次往回调这么多。
const BACK: Duration = Duration::from_secs(24 * 60 * 60);
/// 数据库里每个任务最多留下的运行数。
const KEPT: usize = 50;

/// 登记好的一个普通项目。
async fn plain_project(bench: &Bench, app: &App) -> ProjectId {
    bench.folder("App", &["go.mod"]);
    let root = add_root(app, &bench.work()).await;
    scan(app, &root).await;
    project_at(app, "App").await.id
}

async fn task(app: &App, project: &ProjectId, name: &str) -> TaskId {
    let program = Program::Tool { name: "go".into() };
    let draft = TaskDraft {
        seen: None,
        project_id: project.clone(),
        worktree_id: None,
        name: name.into(),
        spec: TaskSpec::new(TaskKind::Once, program, vec!["test".into()]),
    };
    app.save_task(draft).await.unwrap()
}

/// 直接登记运行，不启动程序。时间取自测试时钟。
struct Runs<'a> {
    bench: &'a Bench,
    store: ProjectStore,
}

impl<'a> Runs<'a> {
    fn new(bench: &'a Bench) -> Self {
        let store = ProjectStore::open(&bench.database()).unwrap();
        Self { bench, store }
    }

    async fn begin(&self, task: &TaskId) -> RunId {
        let id = RunId::new();
        let run = NewRun {
            id: id.clone(),
            task_id: task.clone(),
            task_revision: 1,
            cwd_display_path: "/演示".into(),
            started_ms: self.bench.now(),
        };
        assert_eq!(self.store.begin_run(run).await.unwrap().id, id);
        id
    }

    async fn finish(&self, id: &RunId) {
        let end = RunEnd {
            ended_ms: self.bench.now(),
            outcome: Outcome::Succeeded,
            exit_code: Some(0),
            error: None,
        };
        self.store.finish_run(id, end).await.unwrap();
    }

    async fn run(&self, task: &TaskId) -> RunId {
        let id = self.begin(task).await;
        self.finish(&id).await;
        id
    }

    /// 项目里留下的全部运行，最近的在前。
    async fn kept(&self, project: &ProjectId) -> Vec<RunId> {
        let (_, runs) = self.store.task_board(project).await.unwrap();
        runs.into_iter().map(|run| run.id).collect()
    }
}

/// 任务页上的运行记录，最近的在前。
async fn history(app: &App, project: &ProjectId) -> Vec<RunId> {
    let mut board = app.task_board(project).await.unwrap();
    let history = board.tasks.remove(0).history.into_iter();
    history.map(|run| run.id).collect()
}

#[tokio::test]
async fn the_latest_run_is_the_one_started_last() {
    let bench = Bench::new();
    let app = bench.open();
    let project = plain_project(&bench, &app).await;
    let test = task(&app, &project, "测试").await;
    let runs = Runs::new(&bench);

    let mut newest_first = vec![runs.run(&test).await];
    for turn in [false, true, true, false] {
        if turn {
            bench.turn_back(BACK);
        } else {
            bench.advance(BACK / 2);
        }
        newest_first.insert(0, runs.run(&test).await);
        assert_eq!(history(&app, &project).await, newest_first);
    }
    // 显示的仍是当时的时间，不为了排序改写。
    let view = app.task_board(&project).await.unwrap().tasks.remove(0);
    let times: Vec<_> = view.history.iter().map(|run| run.started_ms).collect();
    assert!(times[1] < times[2] && times[2] < times[3], "{times:?}");
    for run in &view.history {
        assert!(run.end.as_ref().unwrap().ended_ms >= run.started_ms);
    }

    drop((app, runs));
    let app = bench.open();
    assert_eq!(history(&app, &project).await, newest_first);
}

#[tokio::test]
async fn the_earliest_runs_are_the_ones_cleared() {
    let bench = Bench::new();
    let app = bench.open();
    let project = plain_project(&bench, &app).await;
    let test = task(&app, &project, "测试").await;
    let runs = Runs::new(&bench);

    let mut started = Vec::new();
    for number in 0..KEPT + 3 {
        if number == KEPT {
            bench.turn_back(BACK);
        }
        started.push(runs.run(&test).await);
    }
    let newest_first: Vec<_> = started.into_iter().rev().take(KEPT).collect();
    assert_eq!(runs.kept(&project).await, newest_first);
}

#[tokio::test]
async fn unfinished_runs_are_listed_in_the_order_they_started() {
    let bench = Bench::new();
    let app = bench.open();
    let project = plain_project(&bench, &app).await;
    let (server, client) = (
        task(&app, &project, "服务端").await,
        task(&app, &project, "客户端").await,
    );
    let runs = Runs::new(&bench);
    let first = runs.begin(&server).await;
    bench.turn_back(BACK);
    let second = runs.begin(&client).await;

    let active = runs.store.active_runs().await.unwrap().into_iter();
    let ids: Vec<_> = active.map(|run| run.id).collect();
    assert_eq!(ids, [first.clone(), second.clone()]);
    assert_eq!(runs.kept(&project).await, [second, first]);
}

#[tokio::test]
async fn the_bookmark_saved_last_comes_first() {
    let bench = Bench::new();
    let app = bench.open();
    let project = plain_project(&bench, &app).await;
    let save = async |id: Option<&BookmarkId>, note: &str| {
        let draft = BookmarkDraft {
            id: id.cloned(),
            project_id: project.clone(),
            worktree_id: None,
            material_id: None,
            file: None,
            task_id: None,
            note: note.into(),
        };
        app.save_bookmark(draft).await.unwrap().id
    };
    let notes = async |app: &App| -> Vec<String> {
        let bookmarks = app.overview().await.unwrap().bookmarks.into_iter();
        bookmarks.map(|mark| mark.note).collect()
    };

    let first = save(None, "一").await;
    save(None, "二").await;
    assert_eq!(notes(&app).await, ["二", "一"]);
    bench.turn_back(BACK);
    save(Some(&first), "一，改过").await;
    assert_eq!(notes(&app).await, ["一，改过", "二"]);
    bench.turn_back(BACK);
    save(None, "三").await;
    assert_eq!(notes(&app).await, ["三", "一，改过", "二"]);

    let again = bench.open();
    assert_eq!(notes(&again).await, ["三", "一，改过", "二"]);
}

async fn names(app: &App) -> Vec<String> {
    let projects = app.overview().await.unwrap().projects.into_iter();
    projects.map(|project| project.name).collect()
}

#[tokio::test]
async fn the_project_opened_last_comes_first() {
    let bench = Bench::new();
    for name in ["Alpha", "Beta", "Gamma", "Delta"] {
        bench.folder(name, &["go.mod"]);
    }
    let app = bench.open();
    let root = add_root(&app, &bench.work()).await;
    scan(&app, &root).await;
    let open = async |name: &str| {
        let id = project_at(&app, name).await.id;
        app.open_project(&id).await.unwrap();
    };
    open("Gamma").await;
    open("Beta").await;
    bench.turn_back(BACK);
    open("Delta").await;
    // 没有打开过的排在最后。
    assert_eq!(names(&app).await, ["Delta", "Beta", "Gamma", "Alpha"]);
    open("Gamma").await;
    assert_eq!(names(&app).await, ["Gamma", "Delta", "Beta", "Alpha"]);
    let again = bench.open();
    assert_eq!(names(&again).await, ["Gamma", "Delta", "Beta", "Alpha"]);
}

/// 两个项目合并之后，以后打开的那一次为准。
#[tokio::test]
async fn merged_projects_keep_the_later_opening() {
    for (opened, merged) in [
        (["App-b", "App", "Zed"], ["Zed", "App"]),
        (["App", "Zed", "App-b"], ["App", "Zed"]),
    ] {
        let bench = Bench::new();
        let repo = bench.repo("App");
        repo.commit("一", &[("a.txt", "1\n")]);
        let clone = bench.repo("App-b");
        clone.commit("别的历史", &[("b.txt", "2\n")]);
        bench.folder("Zed", &["go.mod"]);
        let app = bench.open();
        scan_allowing(&app, &bench.work(), "App").await;
        let old = project_at(&app, "App-b").await.id;
        app.set_git_access(&old, true).await.unwrap();

        for name in opened {
            let id = project_at(&app, name).await.id;
            app.open_project(&id).await.unwrap();
            // 第一次打开之后往回调，后两次的时间都更早。
            if name == opened[0] {
                bench.turn_back(BACK);
            }
        }
        let time = async |name: &str| project_at(&app, name).await.last_opened_ms;
        let (own, other) = (time("App").await, time("App-b").await);
        let later = if merged[0] == "App" { other } else { own };

        std::fs::remove_dir_all(&clone.dir).unwrap();
        repo.detached_worktree(&clone.dir);
        let outcome = app.set_git_access(&old, true).await.unwrap();
        assert!(outcome.issue.is_none(), "{:?}", outcome.issue);
        assert_eq!(names(&app).await, merged, "依次打开 {opened:?}");
        assert_eq!(time("App").await, later);
    }
}

async fn main_head(app: &App, project: &ProjectId) -> Option<Oid> {
    app.worktrees(project).await.unwrap().remove(0).head
}

#[tokio::test]
async fn a_worktree_shows_what_was_checked_last() {
    let bench = Bench::new();
    let repo = bench.repo("App");
    repo.commit("一", &[("a.txt", "1\n")]);
    let git = RecordingGit::new();
    let app = Arc::new(bench.open_with(git.clone()));
    let (_, project) = scan_allowing(&app, &bench.work(), "App").await;
    let project = project.id;
    let tree = app.worktrees(&project).await.unwrap().remove(0).id;

    // 查看改动和重新核对仓库都会更新它。
    bench.turn_back(BACK);
    let head = repo.commit("二", &[("a.txt", "2\n")]);
    app.worktree_status(&project, &tree).await.unwrap();
    assert_eq!(main_head(&app, &project).await, Some(head));
    bench.turn_back(BACK);
    let head = repo.commit("三", &[("a.txt", "3\n")]);
    app.refresh_project(&project).await.unwrap();
    assert_eq!(main_head(&app, &project).await, Some(head));

    // 先开始的查询后结束，中途时间又往回调过，仍以后开始的为准。
    git.hold_next_status.store(true, Ordering::SeqCst);
    let slow = tokio::spawn({
        let (app, project, tree) = (Arc::clone(&app), project.clone(), tree.clone());
        async move { app.worktree_status(&project, &tree).await }
    });
    git.until_held().await;
    bench.turn_back(BACK);
    let head = repo.commit("四", &[("a.txt", "4\n")]);
    app.refresh_project(&project).await.unwrap();
    git.release.notify_one();
    slow.await.unwrap().unwrap();
    assert_eq!(main_head(&app, &project).await, Some(head));
}

/// 任务按添加的先后排列。编号里带着系统时间，不能用来排序。
#[tokio::test]
async fn tasks_stay_in_the_order_they_were_added() {
    let bench = Bench::new();
    let app = bench.open();
    let project = plain_project(&bench, &app).await;
    // 时间往回调之后生成的编号更小。
    let connection = rusqlite::Connection::open(bench.database()).unwrap();
    for (id, name) in [("b", "先添加"), ("a", "后添加")] {
        connection
            .execute(
                "INSERT INTO tasks (id, project_id, name, spec_json) VALUES (?1, ?2, ?3, '{}')",
                [id, project.as_str(), name],
            )
            .unwrap();
    }
    let board = app.task_board(&project).await.unwrap();
    let names: Vec<_> = board.tasks.iter().map(|task| &task.name[..]).collect();
    assert_eq!(names, ["先添加", "后添加"]);
}
