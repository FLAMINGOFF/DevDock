//! 先开始、却后结束的读取。它看到的是较早的磁盘，不能盖掉、更不能清理后来登记的内容。

mod support;

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use devdock_core::app::{Completeness, ScanEvent};
use devdock_core::domain::catalog::GitAccess;
use devdock_core::domain::ids::ProjectId;
use devdock_core::domain::oid::Oid;
use devdock_core::{App, AppResult, ErrorCode};
use support::*;
use tokio::task::JoinHandle;

/// 开始一次刷新，等它读完仓库、还没有写入时停住。
async fn held_refresh(
    app: &Arc<App>,
    git: &RecordingGit,
    project: &ProjectId,
    at: &AtomicBool,
) -> JoinHandle<AppResult<ProjectId>> {
    at.store(true, Ordering::SeqCst);
    let (app, project) = (Arc::clone(app), project.clone());
    let slow = tokio::spawn(async move { app.refresh_project(&project).await });
    until_held(git).await;
    slow
}

async fn until_held(git: &RecordingGit) {
    let held = tokio::time::timeout(Duration::from_secs(20), git.held.notified());
    held.await.expect("应当停在读取之后");
}

/// 登记的工作树目录和各自的提交。
async fn trees(app: &App, project: &ProjectId) -> Vec<(String, Option<Oid>)> {
    let trees = app.worktrees(project).await.unwrap().into_iter();
    trees
        .map(|tree| (tree.key.name().to_owned(), tree.head))
        .collect()
}

#[tokio::test]
async fn a_late_refresh_gives_way_to_a_newer_scan() {
    let bench = Bench::new();
    let repo = bench.repo("App");
    repo.commit("一", &[("a.txt", "1\n")]);
    let git = RecordingGit::new();
    let app = Arc::new(bench.open_with(git.clone()));
    let (root, project) = scan_allowing(&app, &bench.work(), "App").await;
    let project = project.id;

    let slow = held_refresh(&app, &git, &project, &git.hold_next_listing).await;
    let head = repo.commit("二", &[("a.txt", "2\n")]);
    repo.detached_worktree(&bench.work().join("App-hotfix"));
    scan(&app, &root).await;
    let current = ["App", "App-hotfix"].map(|name| (name.to_owned(), Some(head.clone())));
    assert_eq!(trees(&app, &project).await, current);

    git.release.notify_one();
    // 结果没有用上，但项目确实是最新的，不算出错。
    assert_eq!(slow.await.unwrap().unwrap(), project);
    assert_eq!(trees(&app, &project).await, current);
}

#[tokio::test]
async fn a_slow_scan_gives_way_to_a_newer_refresh() {
    let bench = Bench::new();
    let repo = bench.repo("App");
    repo.commit("一", &[("a.txt", "1\n")]);
    let git = RecordingGit::new();
    let app = Arc::new(bench.open_with(git.clone()));
    let (root, project) = scan_allowing(&app, &bench.work(), "App").await;
    let project = project.id;

    git.hold_next_listing.store(true, Ordering::SeqCst);
    let slow = tokio::spawn({
        let (app, root) = (Arc::clone(&app), root.clone());
        async move { app.scan_root(&root, Arc::new(|_| {})).await }
    });
    until_held(&git).await;
    let head = repo.commit("二", &[("a.txt", "2\n")]);
    repo.detached_worktree(&bench.work().join("App-hotfix"));
    app.refresh_project(&project).await.unwrap();
    git.release.notify_one();
    let report = slow.await.unwrap().unwrap();
    assert_eq!(report.completeness, Completeness::Complete);
    let current = ["App", "App-hotfix"].map(|name| (name.to_owned(), Some(head.clone())));
    assert_eq!(trees(&app, &project).await, current);
}

#[tokio::test]
async fn a_late_refresh_does_not_undo_a_new_permission() {
    // 新旧仓库的数据目录相同，和各不相同。
    for apart in [false, true] {
        let bench = Bench::new();
        let dir = bench.folder("App", &[]);
        if apart {
            let data = bench.outside("数据");
            let place = data.to_str().unwrap();
            git_in(&dir, &["init", "--quiet", "--separate-git-dir", place, "."]);
        }
        let repo = Repo::init(dir.clone());
        repo.commit("旧仓库", &[("a.txt", "1\n")]);
        let git = RecordingGit::new();
        let app = Arc::new(bench.open_with(git.clone()));
        let (_, project) = scan_allowing(&app, &bench.work(), "App").await;
        let project = project.id;

        let slow = held_refresh(&app, &git, &project, &git.hold_next_listing).await;
        std::fs::rename(&dir, bench.outside("旧的")).unwrap();
        let head = bench.repo("App").commit("新仓库", &[("b.txt", "1\n")]);
        let outcome = app.set_git_access(&project, true).await.unwrap();
        assert!(outcome.issue.is_none(), "{:?}", outcome.issue);
        let current = [("App".to_owned(), Some(head))];
        assert_eq!(trees(&app, &project).await, current);

        git.release.notify_one();
        assert_eq!(slow.await.unwrap().unwrap(), project);
        assert_eq!(trees(&app, &project).await, current, "各不相同：{apart}");
        // 登记的仍是新仓库，之后的刷新不会要求再确认一次。
        app.refresh_project(&project).await.unwrap();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_early_listing_does_not_undo_a_newer_worktree() {
    let bench = Bench::new();
    let repo = bench.repo("App");
    repo.commit("一", &[("a.txt", "1\n")]);
    let app = Arc::new(bench.open());
    let (root, project) = scan_allowing(&app, &bench.work(), "App").await;
    let project = project.id;

    // 列目录时它还是一个独立的仓库，随后换成了 App 的工作树，并且已经登记。
    let dir = bench.work().join("App-hotfix");
    Repo::init(dir.clone()).commit("别的仓库", &[]);
    let swapped = Arc::new(AtomicBool::new(false));
    let swap = {
        let (app, project, swapped) = (Arc::clone(&app), project.clone(), Arc::clone(&swapped));
        let (main, runtime) = (repo.dir.clone(), tokio::runtime::Handle::current());
        move |event| {
            let ScanEvent::Progress { projects: 2, .. } = event else {
                return;
            };
            if swapped.swap(true, Ordering::SeqCst) {
                return;
            }
            remove(&dir);
            Repo { dir: main.clone() }.detached_worktree(&dir);
            runtime.block_on(app.refresh_project(&project)).unwrap();
        }
    };
    let report = app.scan_root(&root, Arc::new(swap)).await.unwrap();
    assert!(swapped.load(Ordering::SeqCst), "{report:?}");
    assert_eq!(app.projects().await.unwrap().len(), 1, "{report:?}");
    let names: Vec<_> = trees(&app, &project)
        .await
        .into_iter()
        .map(|it| it.0)
        .collect();
    assert_eq!(names, ["App", "App-hotfix"]);
}

/// 删除一个仓库。Git 的对象文件在 Windows 上是只读的，不能直接删除。
fn remove(dir: &Path) {
    let mut left = vec![dir.to_path_buf()];
    while let Some(dir) = left.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let mut permissions = path.metadata().unwrap().permissions();
            if path.is_dir() {
                left.push(path);
            } else if permissions.readonly() {
                #[expect(clippy::permissions_set_readonly_false, reason = "马上就要删除")]
                permissions.set_readonly(false);
                std::fs::set_permissions(path, permissions).unwrap();
            }
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn a_late_match_does_not_blank_a_newer_version() {
    let bench = Bench::new();
    let repo = bench.repo("App");
    repo.commit("一", &[("a.txt", "1\n")]);
    // 报告针对的提交还只在另一处克隆里。
    let clone = Repo::init(bench.outside("clone"));
    clone.git(&["pull", "--quiet", repo.dir.to_str().unwrap(), "main"]);
    let head = clone.commit("二", &[("a.txt", "2\n")]);
    let name = format!("App-review-{}", short(&head));
    bench.folder(&name, &["报告.md"]);
    let git = RecordingGit::new();
    let app = Arc::new(bench.open_with(git.clone()));
    let (root, project) = scan_allowing(&app, &bench.work(), "App").await;
    let project = project.id;

    let slow = held_refresh(&app, &git, &project, &git.hold_next_lookup).await;
    let source = clone.dir.to_str().unwrap();
    repo.git(&["fetch", "--quiet", source, "main"]);
    scan(&app, &root).await;
    let version = async || material(&app, &project, &name).await.oid;
    assert_eq!(version().await.as_ref(), Some(&head));

    git.release.notify_one();
    slow.await.unwrap().unwrap();
    assert_eq!(version().await.as_ref(), Some(&head));
}

#[tokio::test]
async fn nothing_is_written_after_the_permission_is_withdrawn() {
    let bench = Bench::new();
    let repo = bench.repo("App");
    let head = repo.commit("一", &[("a.txt", "1\n")]);
    bench.folder(&format!("App-review-{}", short(&head)), &["报告.md"]);
    let git = RecordingGit::new();
    let app = Arc::new(bench.open_with(git.clone()));
    let root = add_root(&app, &bench.work()).await;
    scan(&app, &root).await;
    let project = project_at(&app, "App").await.id;

    // 分别停在读完工作树和读完短号的时候收回许可。
    for at in [&git.hold_next_listing, &git.hold_next_lookup] {
        at.store(true, Ordering::SeqCst);
        let slow = tokio::spawn({
            let (app, project) = (Arc::clone(&app), project.clone());
            async move { app.set_git_access(&project, true).await }
        });
        until_held(&git).await;
        let before = trees(&app, &project).await;
        app.set_git_access(&project, false).await.unwrap();
        git.release.notify_one();
        let outcome = slow.await.unwrap().unwrap();
        if before.is_empty() {
            assert_eq!(outcome.issue.unwrap().code, ErrorCode::GitNotAllowed);
        }
        assert_eq!(trees(&app, &project).await, before);
        assert!(app.materials(&project).await.unwrap().is_empty());
        let access = app.project(&project).await.unwrap().git_access;
        assert_eq!(access, GitAccess::Denied);
    }

    app.set_git_access(&project, true).await.unwrap();
    assert_eq!(app.materials(&project).await.unwrap().len(), 1);
}
