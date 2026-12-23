//! 更新书签：换掉的只有用户改过的部分，迟到的保存也不会盖掉更新的内容。

mod support;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use devdock_core::adapters::fs::Presence;
use devdock_core::app::{BookmarkDraft, BookmarkView, Change, TaskDraft, TaskSeen, VersionCheck};
use devdock_core::domain::ids::{ProjectId, TaskId, WorktreeId};
use devdock_core::domain::oid::Oid;
use devdock_core::domain::task::{Program, TaskKind, TaskSpec};
use devdock_core::{App, ErrorCode};
use support::*;

/// 书签现在的全部内容，只换备注。界面更新书签时提交的就是这些。
fn rewrite(mark: &BookmarkView, note: &str) -> BookmarkDraft {
    BookmarkDraft {
        id: Some(mark.id.clone()),
        project_id: mark.project_id.clone(),
        worktree_id: mark.worktree_id.clone(),
        material_id: mark.material_id.clone(),
        file: mark.file.clone(),
        task_id: mark.task_id.clone(),
        note: note.into(),
    }
}

/// 首页上现在的那一条书签。
async fn mark(app: &App) -> BookmarkView {
    let mut bookmarks = app.overview().await.unwrap().bookmarks;
    assert_eq!(bookmarks.len(), 1);
    bookmarks.remove(0)
}

/// 除了备注，书签记着的内容。
fn place(mark: &BookmarkView) -> impl PartialEq + std::fmt::Debug + use<> {
    (
        (mark.worktree_id.clone(), mark.directory.clone()),
        (mark.material_id.clone(), mark.material.clone()),
        (mark.file.clone(), mark.task_id.clone(), mark.head.clone()),
    )
}

async fn task(
    app: &App,
    project: &ProjectId,
    at: Option<&WorktreeId>,
    seen: Option<TaskSeen>,
) -> TaskId {
    let program = Program::Tool { name: "go".into() };
    let draft = TaskDraft {
        seen,
        project_id: project.clone(),
        worktree_id: at.cloned(),
        name: "测试".into(),
        spec: TaskSpec::new(TaskKind::Once, program, vec!["test".into()]),
    };
    app.save_task(draft).await.unwrap()
}

/// 带着资料、文件和任务的书签。
struct Saved {
    bench: Bench,
    app: App,
    project: ProjectId,
    head: Oid,
    linked: WorktreeId,
    mark: BookmarkView,
}

impl Saved {
    async fn new() -> Self {
        let bench = Bench::new();
        let repo = bench.repo("App");
        let head = repo.commit("一", &[("a.txt", "1\n")]);
        repo.detached_worktree(&bench.work().join("App-hotfix"));
        let folder = format!("App-review-{}", short(&head));
        bench.folder(&folder, &["报告.md"]);
        let app = bench.open();
        let (_, project) = scan_allowing(&app, &bench.work(), "App").await;
        let project = project.id;
        let trees = app.worktrees(&project).await.unwrap();
        let at = |name: &str| {
            let found = trees.iter().find(|tree| tree.key.name() == name);
            found.unwrap().id.clone()
        };
        let main = at("App");
        let material = material(&app, &project, &folder).await.material_id;
        let task = task(&app, &project, Some(&main), None).await;
        let draft = BookmarkDraft {
            id: None,
            project_id: project.clone(),
            worktree_id: Some(main),
            material_id: Some(material),
            file: Some("报告.md".into()),
            task_id: Some(task),
            note: "第一版".into(),
        };
        app.save_bookmark(draft).await.unwrap();
        let mark = mark(&app).await;
        Self {
            linked: at("App-hotfix"),
            bench,
            app,
            project,
            head,
            mark,
        }
    }
}

#[tokio::test]
async fn changing_only_the_note_keeps_everything_else_across_restarts() {
    let saved = Saved::new().await;
    drop(saved.app);

    let app = saved.bench.open();
    let before = mark(&app).await;
    assert_eq!(place(&before), place(&saved.mark));
    app.update_bookmark(rewrite(&before, "第二版"), before.seen)
        .await
        .unwrap();
    drop(app);

    let app = saved.bench.open();
    let after = mark(&app).await;
    assert_eq!((&after.id, &after.note[..]), (&saved.mark.id, "第二版"));
    assert_eq!(place(&after), place(&saved.mark));
    let plan = app.preview_resume(&after.id).await.unwrap();
    assert_eq!(plan.directory.presence, Presence::Present);
    assert!(matches!(plan.version, VersionCheck::Same { .. }));
    assert_eq!(plan.material.unwrap().file_present, Some(true));
    let task = plan.task.unwrap();
    assert_eq!(Some(task.id), saved.mark.task_id);
    assert!(!task.moved && task.saved_revision == task.current_revision);
}

#[tokio::test]
async fn what_cannot_be_read_right_now_stays_as_it_was_saved() {
    let saved = Saved::new().await;
    let Saved { app, project, .. } = &saved;
    let task_id = saved.mark.task_id.clone().unwrap();
    let folder = saved
        .bench
        .work()
        .join(saved.mark.material.as_ref().unwrap());

    // 文件没有了，资料整个借走了，收回了 Git 许可，任务改绑到了另一个目录。
    std::fs::remove_file(folder.join("报告.md")).unwrap();
    let update = |note| app.save_bookmark(rewrite(&saved.mark, note));
    update("文件没有了").await.unwrap();
    assert_eq!(place(&mark(app).await), place(&saved.mark));
    std::fs::rename(&folder, saved.bench.outside("借走")).unwrap();
    app.set_git_access(project, false).await.unwrap();
    let seen = Some(TaskSeen {
        id: task_id.clone(),
        revision: 1,
    });
    task(app, project, Some(&saved.linked), seen).await;
    update("都读不到").await.unwrap();
    let after = mark(app).await;
    assert_eq!(
        (&after.note[..], &after.head),
        ("都读不到", &Some(saved.head.clone()))
    );
    assert_eq!(place(&after), place(&saved.mark));
    let plan = app.preview_resume(&after.id).await.unwrap();
    assert_eq!(plan.material.unwrap().presence, Presence::Missing);
    let task = plan.task.unwrap();
    assert!(task.moved);
    assert_eq!((task.saved_revision, task.current_revision), (1, 2));

    // 沿用的只有原来那一处。换成别的文件或新建书签，仍然要现在就能打开。
    let other = BookmarkDraft {
        file: Some("别的.md".into()),
        ..rewrite(&saved.mark, "换一个")
    };
    let fresh = BookmarkDraft {
        id: None,
        ..rewrite(&saved.mark, "新的")
    };
    for draft in [other, fresh] {
        let error = app.save_bookmark(draft).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::PathMissing);
    }
    // 换了目录，版本和任务说的就是另一处了。
    let moved = BookmarkDraft {
        worktree_id: Some(saved.linked.clone()),
        task_id: None,
        ..rewrite(&saved.mark, "换个目录")
    };
    let after = app.save_bookmark(moved).await.unwrap();
    assert_eq!((after.head, after.task_id), (None, None));
    assert_eq!(after.material_id, saved.mark.material_id);
}

/// 书签上写的是任务现在的名称，所以改名之后书签列表也要重新读取。
#[tokio::test]
async fn renaming_a_task_is_announced_to_the_bookmarks_that_show_it() {
    let saved = Saved::new().await;
    let Saved {
        app, project, mark, ..
    } = &saved;
    let board = app.task_board(project).await.unwrap();
    let task = &board.tasks[0];
    assert_eq!(mark.task.as_deref(), Some(&task.name[..]));
    let mut updates = app.subscribe();
    let renamed = TaskDraft {
        seen: Some(TaskSeen {
            id: task.id.clone(),
            revision: task.revision,
        }),
        project_id: project.clone(),
        worktree_id: task.worktree_id.clone(),
        name: "全部测试".into(),
        spec: task.spec.clone().unwrap(),
    };
    app.save_task(renamed).await.unwrap();
    let mut told = Vec::new();
    while let Ok(update) = tokio::time::timeout(Duration::from_millis(100), updates.next()).await {
        told.push(update.unwrap().change);
    }
    assert!(told.contains(&Change::Catalog), "{told:?}");
    let marks = app.overview().await.unwrap().bookmarks;
    assert_eq!(marks[0].task.as_deref(), Some("全部测试"));
    // 名称不属于书签保存的内容，正在进行的更新不受影响。
    assert_eq!(marks[0].seen, mark.seen);
}

#[tokio::test]
async fn an_update_made_from_an_older_view_is_refused() {
    let saved = Saved::new().await;
    let app = &saved.app;
    let without_material = BookmarkDraft {
        material_id: None,
        file: None,
        ..rewrite(&saved.mark, "去掉资料")
    };
    let seen = saved.mark.seen.clone();
    let now = app.update_bookmark(without_material, seen.clone());
    let now = now.await.unwrap();
    assert_eq!((&now.material_id, &now.file), (&None, &None));

    let late = app.update_bookmark(rewrite(&saved.mark, "照着旧内容"), seen);
    assert_eq!(late.await.unwrap_err().code, ErrorCode::Stale);
    assert_eq!(mark(app).await.note, "去掉资料");
    // 保存之后返回的就是现在的内容，可以接着更新。
    app.update_bookmark(rewrite(&now, "接着写"), now.seen)
        .await
        .unwrap();
    assert_eq!(mark(app).await.note, "接着写");
}

#[tokio::test]
async fn a_late_save_neither_overwrites_nor_brings_back_a_bookmark() {
    let bench = Bench::new();
    bench.repo("App").commit("一", &[("a.txt", "1\n")]);
    let git = RecordingGit::new();
    let app = Arc::new(bench.open_with(git.clone()));
    let (root, project) = scan_allowing(&app, &bench.work(), "App").await;
    let draft = |id, note: &str| BookmarkDraft {
        id,
        project_id: project.id.clone(),
        worktree_id: None,
        material_id: None,
        file: None,
        task_id: None,
        note: note.into(),
    };
    /// 开始保存，读完版本之后停住。
    async fn slow(
        app: &Arc<App>,
        git: &RecordingGit,
        draft: BookmarkDraft,
    ) -> tokio::task::JoinHandle<Option<ErrorCode>> {
        git.hold_next_head.store(true, Ordering::SeqCst);
        let app = Arc::clone(app);
        let late =
            tokio::spawn(async move { app.save_bookmark(draft).await.err().map(|it| it.code) });
        git.until_held().await;
        late
    }

    let id = app.save_bookmark(draft(None, "一")).await.unwrap().id;
    let late = slow(&app, &git, draft(Some(id.clone()), "迟到的")).await;
    app.save_bookmark(draft(Some(id.clone()), "二"))
        .await
        .unwrap();
    git.release.notify_one();
    assert_eq!(late.await.unwrap(), Some(ErrorCode::Stale));
    assert_eq!(mark(&app).await.note, "二");

    let late = slow(&app, &git, draft(Some(id.clone()), "迟到的")).await;
    app.delete_bookmark(&id).await.unwrap();
    git.release.notify_one();
    assert_eq!(late.await.unwrap(), Some(ErrorCode::NotFound));
    assert!(app.overview().await.unwrap().bookmarks.is_empty());

    // 项目在这期间移除了，也不会留下没有归属的书签。
    let late = slow(&app, &git, draft(None, "新的")).await;
    app.remove_root(&root).await.unwrap();
    git.release.notify_one();
    assert_eq!(late.await.unwrap(), Some(ErrorCode::Stale));
    assert!(app.overview().await.unwrap().bookmarks.is_empty());
}
