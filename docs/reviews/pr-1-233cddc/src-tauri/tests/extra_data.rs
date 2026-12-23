//! Additional PR #1 behavior probes against the same public app API.
mod support;

use std::sync::{Arc, atomic::Ordering};
use std::time::Duration;
use support::*;

#[tokio::test]
async fn late_refresh_cannot_turn_an_already_registered_project_back_into_a_suggestion() {
    let bench = Bench::new();
    let git = RecordingGit::new();
    let repo = bench.repo("App");
    let head = repo.commit("base", &[("a", "a")]);
    let report = format!("App-review-{}", short(&head));
    bench.folder(&report, &["notes.md"]);
    let app = Arc::new(bench.open_with(git.clone()));
    let (root, project) = scan_allowing(&app, &bench.work(), "App").await;
    let original = app.materials(&project.id).await.unwrap();
    assert_eq!(original.len(), 1);
    assert!(!original[0].manual);

    // Pause in the Git short-ID resolution after the refresh snapshots occupied paths.
    git.hold_next_lookup.store(true, Ordering::SeqCst);
    let refresh = tokio::spawn({
        let (app, id) = (Arc::clone(&app), project.id.clone());
        async move { app.refresh_project(&id).await }
    });
    tokio::time::timeout(Duration::from_secs(20), git.held.notified())
        .await
        .expect("expected stale short-ID lookup");
    app.register_folder(&root, &report).await.unwrap();
    assert!(app.materials(&project.id).await.unwrap().is_empty());
    git.release.notify_one();
    refresh.await.unwrap().unwrap();
    assert_eq!(app.projects().await.unwrap().len(), 2);
    let after = app.materials(&project.id).await.unwrap();
    assert!(
        after.is_empty(),
        "late refresh re-created withdrawn automatic material: {after:?}"
    );
}

#[tokio::test]
async fn a_bookmarked_external_worktree_should_not_be_counted_twice_after_removal() {
    use devdock_core::app::BookmarkDraft;
    let bench = Bench::new();
    let repo = bench.repo("App");
    repo.commit("base", &[("a", "a")]);
    let elsewhere = bench.outside("Second");
    std::fs::create_dir(&elsewhere).unwrap();
    repo.detached_worktree(&elsewhere.join("App-hotfix"));
    let app = bench.open();
    let (_, project) = scan_allowing(&app, &bench.work(), "App").await;
    let second = add_root(&app, &elsewhere).await;
    scan(&app, &second).await;
    let before = app.project_view(&project.id).await.unwrap();
    let hotfix = before
        .worktrees
        .iter()
        .find(|tree| tree.name == "App-hotfix")
        .unwrap();
    assert!(before.outside.is_empty());
    let mark = app
        .save_bookmark(BookmarkDraft {
            id: None,
            project_id: project.id.clone(),
            worktree_id: Some(hotfix.id.clone()),
            material_id: None,
            file: None,
            task_id: None,
            note: "keep this workspace".into(),
        })
        .await
        .unwrap();
    app.remove_root(&second).await.unwrap();
    app.refresh_project(&project.id).await.unwrap();
    let view = app.project_view(&project.id).await.unwrap();
    assert!(
        app.overview()
            .await
            .unwrap()
            .bookmarks
            .iter()
            .any(|m| m.id == mark.id)
    );
    let shown = view
        .worktrees
        .iter()
        .filter(|t| t.name == "App-hotfix")
        .count();
    let outside = view
        .outside
        .iter()
        .filter(|path| path.ends_with("App-hotfix"))
        .count();
    assert_eq!(
        (shown, outside),
        (0, 1),
        "one worktree shown twice, inside={shown}, outside={outside}"
    );
}

#[tokio::test]
async fn a_manual_project_is_also_visible_when_it_is_the_inner_workspace_itself() {
    let bench = Bench::new();
    let notes = bench.folder("Notes", &["one.md"]);
    let app = bench.open();
    let outer = add_root(&app, &bench.work()).await;
    let project = app.register_folder(&outer, "Notes").await.unwrap();
    assert_eq!(scan(&app, &outer).await.projects[0].project_id, project.id);
    let inner = add_root(&app, &notes).await;
    let report = scan(&app, &inner).await;
    assert_eq!(app.projects().await.unwrap().len(), 1);
    assert!(
        report
            .projects
            .iter()
            .any(|p| p.project_id == project.id && p.rel.is_empty()),
        "inner workspace omits the manually registered root project: {report:?}"
    );
}

#[tokio::test]
async fn a_partial_scan_must_not_replace_the_last_complete_scan_time() {
    use devdock_core::app::Completeness;
    let bench = Bench::new();
    let repo = bench.repo("App");
    repo.commit("first", &[("a", "a")]);
    let app = bench.open();
    let (root, _) = scan_allowing(&app, &bench.work(), "App").await;
    let before = app.roots().await.unwrap()[0].scanned_ms;
    assert!(before.is_some());
    bench.advance(Duration::from_secs(60));
    std::fs::rename(repo.dir.join(".git/HEAD"), bench.outside("HEAD")).unwrap();
    let report = scan(&app, &root).await;
    assert_eq!(report.completeness, Completeness::Partial);
    let after = app.roots().await.unwrap()[0].scanned_ms;
    assert_eq!(
        after, before,
        "partial scan shown in the UI as the last complete scan"
    );
}
