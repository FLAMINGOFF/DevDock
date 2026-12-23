//! Regression probes for material associations and bookmark continuity.
mod support;

use devdock_core::app::{BookmarkDraft, TaskDraft};
use devdock_core::domain::material::LinkState;
use devdock_core::domain::task::{Program, TaskKind, TaskSpec};
use support::*;

#[tokio::test]
async fn removing_a_material_root_previews_cross_root_review_loss() {
    let bench = Bench::new();
    let head = bench.repo("App").commit("first", &[("a.txt", "a\n")]);
    let reports = bench.outside("reports");
    write(&reports.join("plans"), "file.md", "report");
    let app = bench.open();
    let (_, project) = scan_allowing(&app, &bench.work(), "App").await;
    let root = add_root(&app, &reports).await;
    let material_id = app
        .attach_material(&project.id, &root, "plans", Some(head))
        .await
        .unwrap();
    let mark = app
        .save_bookmark(BookmarkDraft {
            id: None,
            project_id: project.id.clone(),
            worktree_id: None,
            material_id: Some(material_id),
            file: Some("file.md".into()),
            task_id: None,
            note: "keep my report".into(),
        })
        .await
        .unwrap();
    assert_eq!(mark.file.as_deref(), Some("file.md"));
    let before = app.materials(&project.id).await.unwrap();
    assert_eq!(before.len(), 1);
    assert_eq!(before[0].state, LinkState::Confirmed);
    let preview = app.root_usage(&root).await.unwrap();
    app.remove_root(&root).await.unwrap();
    let after = app.materials(&project.id).await.unwrap();
    let saved = app.preview_resume(&mark.id).await.unwrap();
    assert_eq!(
        preview.reviews,
        before.len() - after.len(),
        "removal preview {preview:?}, remaining bookmark file {:?}",
        saved.bookmark.file
    );
}

#[tokio::test]
async fn manual_pending_material_with_a_date_survives_rescan() {
    let bench = Bench::new();
    let repo = bench.repo("App");
    let name = "App-backup-20261222";
    bench.folder(name, &["notes.md"]);
    assert!(
        repo.git(&["rev-parse", "--disambiguate=20261222"])
            .is_empty()
    );
    let app = bench.open();
    let (root, project) = scan_allowing(&app, &bench.work(), "App").await;
    assert!(app.materials(&project.id).await.unwrap().is_empty());
    let id = app
        .attach_material(&project.id, &root, name, None)
        .await
        .unwrap();
    let initial = material(&app, &project.id, name).await;
    assert_eq!(initial.material_id, id);
    assert_eq!(initial.state, LinkState::Candidate);
    let report = scan(&app, &root).await;
    assert!(report.issues.is_empty(), "{:?}", report.issues);
    let after = app.materials(&project.id).await.unwrap();
    assert!(
        after.iter().any(|link| link.material_id == id),
        "manual attachment disappeared after scanning: {after:?}"
    );
}

#[tokio::test]
async fn task_saved_before_git_access_can_be_bookmarked_in_same_main_directory() {
    let bench = Bench::new();
    bench.repo("App").commit("first", &[("a.txt", "a\n")]);
    let app = bench.open();
    let root = add_root(&app, &bench.work()).await;
    scan(&app, &root).await;
    let project = project_at(&app, "App").await;
    assert!(app.worktrees(&project.id).await.unwrap().is_empty());
    let task = app
        .save_task(TaskDraft {
            seen: None,
            project_id: project.id.clone(),
            worktree_id: None,
            name: "Check".into(),
            spec: TaskSpec {
                v: 1,
                kind: TaskKind::Once,
                program: Program::Tool { name: "go".into() },
                cwd: ".".into(),
                args: vec!["version".into()],
                port: None,
                ready: None,
            },
        })
        .await
        .unwrap();
    let access = app.set_git_access(&project.id, true).await.unwrap();
    assert!(access.issue.is_none(), "{:?}", access.issue);
    let view = app.project_view(&project.id).await.unwrap();
    let main = view.worktrees.iter().find(|tree| tree.main).unwrap();
    let board = app.task_board(&project.id).await.unwrap();
    let selected = board.tasks.iter().find(|t| t.id == task).unwrap();
    // BookmarkDialog offers the task precisely when these paths agree.
    assert_eq!(selected.directory, main.path);
    let saved = app
        .save_bookmark(BookmarkDraft {
            id: None,
            project_id: project.id,
            worktree_id: Some(main.id.clone()),
            material_id: None,
            file: None,
            task_id: Some(task.clone()),
            note: "same directory".into(),
        })
        .await
        .expect("the main worktree and project root point to the same directory");
    assert_eq!(saved.task_id, Some(task));
    let plan = app.preview_resume(&saved.id).await.unwrap();
    assert!(!plan.task.unwrap().moved, "the task never moved");
}
