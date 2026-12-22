//! Additional regression checks for DevDock PR #1. Use the PR's tests/support fixtures.
mod support;
use devdock_core::adapters::git::GitReader;

use devdock_core::app::{Completeness, ScanEvent};
use std::sync::{Arc, atomic::Ordering};
use support::*;

#[tokio::test]
async fn control_independent_clones_stay_distinct() {
    let bench = Bench::new();
    let one = bench.repo("one");
    one.commit("base", &[("a", "value")]);
    let dir = bench.work().join("two");
    git_in(
        &bench.work(),
        &[
            "clone",
            "--quiet",
            "--local",
            one.dir.to_str().unwrap(),
            dir.to_str().unwrap(),
        ],
    );
    let app = bench.open();
    let (root, first) = scan_allowing(&app, &bench.work(), "one").await;
    let second = project_at(&app, "two").await;
    let result = app.set_git_access(&second.id, true).await.unwrap();
    assert!(result.issue.is_none());
    assert_ne!(first.id, result.project_id);
    assert_eq!(scan(&app, &root).await.projects.len(), 2);
    assert_eq!(app.worktrees(&first.id).await.unwrap().len(), 1);
    assert_eq!(app.worktrees(&second.id).await.unwrap().len(), 1);
}

#[tokio::test]
async fn control_staged_and_unstaged_same_path_counts_once() {
    let bench = Bench::new();
    let repo = bench.repo("App");
    repo.commit("base", &[("a", "zero")]);
    repo.write("a", "one");
    repo.git(&["add", "a"]);
    repo.write("a", "two");
    let app = bench.open();
    let (_, p) = scan_allowing(&app, &bench.work(), "App").await;
    let tree = &app.worktrees(&p.id).await.unwrap()[0];
    let view = app.local_changes(&p.id, &tree.id).await.unwrap();
    assert_eq!(
        (
            view.summary.files,
            view.summary.staged,
            view.summary.unstaged
        ),
        (1, 1, 1)
    );
}

#[tokio::test]
async fn cli_rejects_ambiguous_project_names() {
    let b = Bench::new();
    b.repo("one/App").commit("one", &[]);
    b.repo("two/App").commit("two", &[]);
    let Some(example) = std::env::var_os("DEVDOCK_REVIEW_EXAMPLE") else {
        eprintln!("CLI check requires DEVDOCK_REVIEW_EXAMPLE pointing to the built scan binary");
        return;
    };
    let result = std::process::Command::new(example)
        .arg(b.work())
        .args(["--allow", "App"])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&result.stdout);
    assert!(
        !result.status.success(),
        "ambiguous --allow accepted: {text}"
    );
}

#[tokio::test]
async fn registering_sample_preserves_existing_project_preferences() {
    let b = Bench::new();
    b.repo("HarborAPI").commit("normal project", &[]);
    let app = b.open();
    let root = add_root(&app, &b.work()).await;
    scan(&app, &root).await;
    let real = project_at(&app, "HarborAPI").await;
    app.set_git_access(&real.id, false).await.unwrap();
    let sample = b.outside("sample");
    let git = devdock_core::adapters::git::GitCli::detect();
    devdock_core::sample::generate(git.program().unwrap(), None, &sample).unwrap();
    devdock_core::sample::register(&app, &sample).await.unwrap();
    assert_eq!(
        app.project(&real.id).await.unwrap().git_access,
        devdock_core::domain::catalog::GitAccess::Denied
    );
}

#[test]
fn future_db_is_rejected_without_persistent_changes() {
    let b = Bench::new();
    let path = b.database();
    let open = || rusqlite::Connection::open(&path).unwrap();
    open()
        .execute_batch("PRAGMA journal_mode=DELETE; PRAGMA user_version=99;")
        .unwrap();
    assert!(devdock_core::adapters::sqlite::ProjectStore::open(&path).is_err());
    let mode: String = open()
        .query_row("PRAGMA journal_mode", [], |r| r.get(0))
        .unwrap();
    assert_eq!(mode, "delete");
}

#[test]
fn negative_db_version_returns_error_without_panicking() {
    let b = Bench::new();
    let path = b.database();
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch("PRAGMA user_version=-1;")
        .unwrap();
    assert!(devdock_core::adapters::sqlite::ProjectStore::open(&path).is_err());
}

#[tokio::test]
async fn replacement_repository_is_not_the_old_tree() {
    let b = Bench::new();
    let repo = b.repo("A");
    let first = repo.commit("init", &[("a", "first")]);
    let old = repo.detached_worktree(&b.work().join("tree"));
    let a = b.open();
    let (_, p) = scan_allowing(&a, &b.work(), "A").await;
    let tree = a
        .worktrees(&p.id)
        .await
        .unwrap()
        .into_iter()
        .find(|w| w.key.name() == "tree")
        .unwrap();
    std::fs::rename(old.dir, b.outside("moved")).unwrap();
    let second = b.repo("tree").commit("another", &[("b", "second")]);
    assert_ne!(first, second);
    let result = a.local_changes(&p.id, &tree.id).await;
    eprintln!("old={first:?} other={second:?} result={result:?}");
    assert!(
        result.is_err(),
        "stale tree accepted another repository's HEAD"
    );
}

#[tokio::test]
async fn stale_single_refresh_does_not_prune_new_tree() {
    let b = Bench::new();
    let repo = b.repo("A");
    repo.commit("base", &[]);
    let g = RecordingGit::new();
    let a = Arc::new(b.open_with(g.clone()));
    let (root, p) = scan_allowing(&a, &b.work(), "A").await;
    g.hold_next_listing.store(true, Ordering::SeqCst);
    let old = tokio::spawn({
        let app = a.clone();
        let id = p.id.clone();
        async move { app.refresh_project(&id).await }
    });
    tokio::time::timeout(std::time::Duration::from_secs(15), g.held.notified())
        .await
        .unwrap();
    let _new = repo.detached_worktree(&b.work().join("new"));
    scan(&a, &root).await;
    assert_eq!(a.worktrees(&p.id).await.unwrap().len(), 2);
    g.release.notify_one();
    let _ = old.await.unwrap();
    assert_eq!(
        a.worktrees(&p.id).await.unwrap().len(),
        2,
        "stale refresh pruned the newly indexed tree"
    );
}

#[tokio::test]
async fn overlapping_root_keeps_project_visible() {
    let b = Bench::new();
    b.folder("team/App", &["go.mod"]);
    let a = b.open();
    let outer = add_root(&a, &b.work()).await;
    assert_eq!(scan(&a, &outer).await.projects.len(), 1);
    let inner = add_root(&a, &b.work().join("team")).await;
    let result = scan(&a, &inner).await;
    assert_eq!(
        result.projects.len(),
        1,
        "nested root missing project: {result:?}"
    );
}

#[tokio::test]
async fn additional_root_syncs_existing_owner() {
    let b = Bench::new();
    let repo = b.repo("A");
    repo.commit("base", &[]);
    let second = b.outside("other");
    std::fs::create_dir_all(&second).unwrap();
    repo.detached_worktree(&second.join("newtree"));
    let a = b.open();
    let (_, p) = scan_allowing(&a, &b.work(), "A").await;
    assert_eq!(a.worktrees(&p.id).await.unwrap().len(), 1);
    let other = add_root(&a, &second).await;
    let report = scan(&a, &other).await;
    assert_eq!(
        a.worktrees(&p.id).await.unwrap().len(),
        2,
        "missing worktree after adding second root: {report:?}"
    );
}

#[tokio::test]
async fn cancelled_at_last_progress_is_not_complete() {
    let b = Bench::new();
    let a = Arc::new(b.open());
    let root = add_root(&a, &b.work()).await;
    let result = a
        .scan_root(
            &root,
            Arc::new({
                let app = a.clone();
                let id = root.clone();
                move |e| {
                    if matches!(e, ScanEvent::Progress { .. }) {
                        app.cancel_scan(&id)
                    }
                }
            }),
        )
        .await
        .unwrap();
    assert_eq!(result.completeness, Completeness::Cancelled);
    assert_eq!(a.roots().await.unwrap()[0].scanned_ms, None);
}

#[tokio::test]
async fn deleted_from_index_but_present_counts_once() {
    let b = Bench::new();
    let repo = b.repo("App");
    repo.commit("init", &[("a.txt", "a")]);
    repo.git(&["rm", "--cached", "a.txt"]);
    let a = b.open();
    let (_, p) = scan_allowing(&a, &b.work(), "App").await;
    let t = &a.worktrees(&p.id).await.unwrap()[0];
    let view = a.local_changes(&p.id, &t.id).await.unwrap();
    assert_eq!(
        (
            view.summary.files,
            view.summary.staged,
            view.summary.untracked
        ),
        (1, 1, 1),
        "{:?}",
        view.files
    );
}

#[tokio::test]
async fn untracked_files_are_counted_as_files() {
    let b = Bench::new();
    let repo = b.repo("App");
    repo.commit("init", &[]);
    repo.write("new/a.txt", "A");
    repo.write("new/b.txt", "B");
    let a = b.open();
    let (_, p) = scan_allowing(&a, &b.work(), "App").await;
    let t = &a.worktrees(&p.id).await.unwrap()[0];
    let view = a.local_changes(&p.id, &t.id).await.unwrap();
    assert_eq!(view.summary.untracked, 2, "{:?}", view.files);
}

#[tokio::test]
async fn stale_neighbor_does_not_hide_healthy_material() {
    let b = Bench::new();
    let one = b.repo("App");
    let id = one.commit("init", &[]);
    let two = b.repo("Other");
    let id2 = two.commit("other", &[]);
    let a = b.open();
    let (root, p) = scan_allowing(&a, &b.work(), "App").await;
    let other = project_at(&a, "Other").await;
    assert!(
        a.set_git_access(&other.id, true)
            .await
            .unwrap()
            .issue
            .is_none()
    );
    std::fs::rename(two.dir.join(".git"), b.outside("git-offline")).unwrap();
    two.write("go.mod", "module other");
    b.folder(&format!("App-review-{}", short(&id)), &["results.txt"]);
    b.folder(&format!("Other-review-{}", short(&id2)), &["results.txt"]);
    let report = scan(&a, &root).await;
    assert_eq!(
        a.materials(&p.id).await.unwrap().len(),
        1,
        "issues: {:?}",
        report.issues
    );
}

#[tokio::test]
async fn separate_git_metadata_uses_actual_working_directory() {
    let b = Bench::new();
    let path = b.folder("App", &[]);
    let meta = b.outside("metadata");
    git_in(
        &path,
        &[
            "init",
            "--quiet",
            "--separate-git-dir",
            meta.to_str().unwrap(),
        ],
    );
    let repo = Repo { dir: path };
    repo.commit("init", &[("a", "hello")]);
    let a = b.open();
    let (_, p) = scan_allowing(&a, &b.work(), "App").await;
    let trees = a.worktrees(&p.id).await.unwrap();
    assert_eq!(trees.len(), 1, "outside: {:?}", a.worktrees_outside(&p.id));
    assert_eq!(trees[0].key.name(), "App");
}

#[tokio::test]
async fn new_project_does_not_remain_a_material_candidate() {
    let b = Bench::new();
    let repo = b.repo("App");
    let id = repo.commit("init", &[]);
    let name = format!("App-review-{}", short(&id));
    b.folder(&name, &["results.txt"]);
    let a = b.open();
    let (root, p) = scan_allowing(&a, &b.work(), "App").await;
    assert_eq!(a.materials(&p.id).await.unwrap().len(), 1);
    b.folder(&name, &["go.mod"]);
    let report = scan(&a, &root).await;
    assert_eq!(report.projects.len(), 2);
    assert!(
        a.materials(&p.id).await.unwrap().is_empty(),
        "new project still offered as a material"
    );
}

#[cfg(windows)]
#[tokio::test]
async fn case_rename_preserves_worktree_id() {
    let b = Bench::new();
    let repo = b.repo("App");
    repo.commit("init", &[]);
    let a = b.open();
    let (root, p) = scan_allowing(&a, &b.work(), "App").await;
    let before = a.worktrees(&p.id).await.unwrap()[0].id.clone();
    std::fs::rename(&repo.dir, b.work().join("APP")).unwrap();
    if !repo.dir.exists() {
        return;
    }
    let result = scan(&a, &root).await;
    assert!(result.issues.is_empty(), "issues: {:?}", result.issues);
    assert_eq!(a.worktrees(&p.id).await.unwrap()[0].id, before);
}

#[tokio::test]
async fn damaged_neighbor_does_not_hide_healthy_material() {
    let b = Bench::new();
    let one = b.repo("App");
    let id = one.commit("init", &[]);
    let two = b.repo("Other");
    let id2 = two.commit("other", &[]);
    let a = b.open();
    let (root, p) = scan_allowing(&a, &b.work(), "App").await;
    let other = project_at(&a, "Other").await;
    assert!(
        a.set_git_access(&other.id, true)
            .await
            .unwrap()
            .issue
            .is_none()
    );
    std::fs::rename(two.dir.join(".git").join("HEAD"), b.outside("git-offline")).unwrap();
    two.write("go.mod", "module other");
    b.folder(&format!("App-review-{}", short(&id)), &["results.txt"]);
    b.folder(&format!("Other-review-{}", short(&id2)), &["results.txt"]);
    let report = scan(&a, &root).await;
    assert_eq!(
        a.materials(&p.id).await.unwrap().len(),
        1,
        "issues: {:?}",
        report.issues
    );
}
