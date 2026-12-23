//! 目录属于哪个仓库以磁盘上的标记为准。同一个位置先后放过不同的仓库时，各自的记录不能混在
//! 一起，也不能就此卡住。

mod support;

use devdock_core::adapters::sqlite::{ProjectStore, ReviewDecision};
use devdock_core::app::{BookmarkDraft, ScanReport};
use devdock_core::domain::catalog::{Catalog, GitAccess};
use devdock_core::domain::ids::{ProjectId, WorktreeId};
use devdock_core::domain::location::PathKey;
use devdock_core::{App, ErrorCode};
use support::*;

async fn bookmark(app: &App, project: &ProjectId, worktree: Option<&WorktreeId>, note: &str) {
    app.save_bookmark(BookmarkDraft {
        id: None,
        project_id: project.clone(),
        worktree_id: worktree.cloned(),
        material_id: None,
        file: None,
        task_id: None,
        note: note.to_owned(),
    })
    .await
    .unwrap();
}

async fn folders(app: &App, project: &ProjectId) -> Vec<String> {
    let trees = app.worktrees(project).await.unwrap();
    trees
        .iter()
        .map(|tree| tree.key.name().to_owned())
        .collect()
}

fn codes(report: &ScanReport) -> Vec<(&str, ErrorCode)> {
    let issues = report.issues.iter();
    issues.map(|issue| (&issue.rel[..], issue.code)).collect()
}

/// 独立的克隆换成了另一个仓库的工作树。
#[tokio::test]
async fn a_clone_turned_into_a_worktree_is_merged_after_confirmation() {
    let bench = Bench::new();
    let app_repo = bench.repo("App");
    let head = app_repo.commit("一", &[("a.txt", "1\n")]);
    let clone = bench.repo("App-b");
    clone.commit("别的历史", &[("b.txt", "2\n")]);

    let app = bench.open();
    let (root, main) = scan_allowing(&app, &bench.work(), "App").await;
    let old = project_at(&app, "App-b").await;
    app.set_git_access(&old.id, true).await.unwrap();
    bookmark(&app, &old.id, None, "留着").await;

    std::fs::remove_dir_all(&clone.dir).unwrap();
    app_repo.detached_worktree(&clone.dir);
    app_repo.write("a.txt", "改动\n");

    let report = scan(&app, &root).await;
    assert_eq!(codes(&report), [], "主仓库不受影响：{:?}", report.issues);
    assert_eq!(folders(&app, &main.id).await, ["App"]);

    // 原来的项目不会显示另一个仓库的状态，要用户确认之后才改绑。
    let tree = app.worktrees(&old.id).await.unwrap()[0].id.clone();
    let error = app.worktree_status(&old.id, &tree).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::RepoChanged);
    let error = app.refresh_project(&old.id).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::RepoChanged);

    let outcome = app.set_git_access(&old.id, true).await.unwrap();
    assert!(outcome.issue.is_none(), "{:?}", outcome.issue);
    assert_eq!(outcome.project_id, main.id);
    assert_eq!(folders(&app, &main.id).await, ["App", "App-b"]);
    let overview = app.overview().await.unwrap();
    assert_eq!(overview.projects.len(), 1);
    assert_eq!(overview.bookmarks[0].project_id, main.id);
    let trees = app.worktrees(&main.id).await.unwrap();
    assert_eq!(
        overview.bookmarks[0].worktree_id.as_ref(),
        Some(&trees[1].id)
    );
    assert_eq!(trees[1].head.as_ref(), Some(&head));
    assert_eq!(codes(&scan(&app, &root).await), []);
}

/// 要合并的两个项目对同一份资料的决定不同。只能留下一个，所以先由用户取舍。
#[tokio::test]
async fn a_clone_is_not_merged_while_two_decisions_differ() {
    let bench = Bench::new();
    let app_repo = bench.repo("App");
    let head = app_repo.commit("一", &[("a.txt", "1\n")]);
    let clone = bench.repo("App-b");
    let other = clone.commit("别的历史", &[("b.txt", "2\n")]);
    bench.folder("共用", &["报告.md"]);
    let app = bench.open();
    let (root, main) = scan_allowing(&app, &bench.work(), "App").await;
    let old = project_at(&app, "App-b").await;
    app.set_git_access(&old.id, true).await.unwrap();
    for (project, oid) in [(&main.id, &head), (&old.id, &other)] {
        let added = app.attach_material(project, &root, "共用", Some(oid.clone()));
        added.await.unwrap();
    }
    std::fs::remove_dir_all(&clone.dir).unwrap();
    app_repo.detached_worktree(&clone.dir);
    scan(&app, &root).await;

    let links = async |project: &ProjectId| app.materials(project).await.unwrap_or_default();
    let before = (links(&main.id).await, links(&old.id).await);
    let outcome = app.set_git_access(&old.id, true).await.unwrap();
    let issue = outcome.issue.unwrap();
    assert_eq!(issue.code, ErrorCode::InvalidInput);
    assert!(issue.message.contains("「共用」"), "{}", issue.message);
    assert_eq!(outcome.project_id, old.id);
    assert_eq!((links(&main.id).await, links(&old.id).await), before);

    let link = &before.1[0];
    let reopen = ReviewDecision::Reopen;
    app.review_material(&old.id, &link.material_id, seen(link), reopen)
        .await
        .unwrap();
    let outcome = app.set_git_access(&old.id, true).await.unwrap();
    assert!(outcome.issue.is_none(), "{:?}", outcome.issue);
    assert_eq!(outcome.project_id, main.id);
    assert_eq!(links(&main.id).await, before.0);
    // 刚才的扫描结果里，也不再列出并过去的项目。
    let report = app.scan_report(&root).await.unwrap().unwrap();
    let listed = report.projects.iter().map(|item| &item.project_id);
    assert_eq!(listed.collect::<Vec<_>>(), [&main.id]);
}

/// 工作树删掉之后，原处放了一个独立的仓库。
#[tokio::test]
async fn a_repository_in_place_of_a_worktree_is_its_own_project() {
    for told in [true, false] {
        let bench = Bench::new();
        let main_repo = bench.repo("App");
        main_repo.commit("一", &[("a.txt", "1\n")]);
        let linked = main_repo.detached_worktree(&bench.work().join("App-b"));
        let app = bench.open();
        let (root, main) = scan_allowing(&app, &bench.work(), "App").await;
        assert_eq!(folders(&app, &main.id).await, ["App", "App-b"]);

        std::fs::remove_dir_all(&linked.dir).unwrap();
        if told {
            main_repo.git(&["worktree", "prune"]);
        }
        let other = bench.repo("App-b");
        let head = other.commit("别的历史", &[("b.txt", "2\n")]);

        let report = scan(&app, &root).await;
        assert_eq!(codes(&report), []);
        assert_eq!(folders(&app, &main.id).await, ["App"]);
        let own = project_at(&app, "App-b").await;
        assert_eq!(own.git_access, GitAccess::Ask, "新的仓库要另外许可");
        let outcome = app.set_git_access(&own.id, true).await.unwrap();
        assert!(outcome.issue.is_none(), "{:?}", outcome.issue);
        assert_eq!(outcome.project_id, own.id);
        let trees = app.worktrees(&own.id).await.unwrap();
        assert_eq!(trees[0].head.as_ref(), Some(&head));
    }
}

/// 还有书签指着原来的工作树时，先说明原因，由用户处理。
#[tokio::test]
async fn records_bound_to_a_replaced_worktree_are_not_reassigned() {
    let bench = Bench::new();
    let main_repo = bench.repo("App");
    main_repo.commit("一", &[("a.txt", "1\n")]);
    let linked = main_repo.detached_worktree(&bench.work().join("App-b"));
    let app = bench.open();
    let (root, main) = scan_allowing(&app, &bench.work(), "App").await;
    let tree = app.worktrees(&main.id).await.unwrap()[1].id.clone();
    bookmark(&app, &main.id, Some(&tree), "留着").await;

    std::fs::remove_dir_all(&linked.dir).unwrap();
    let other = bench.repo("App-b");
    other.commit("别的历史", &[("b.txt", "2\n")]);
    other.write("b.txt", "改动\n");

    let report = scan(&app, &root).await;
    assert_eq!(codes(&report), [("App-b", ErrorCode::RepoChanged)]);
    assert!(report.issues[0].message.contains("App"));
    assert_eq!(folders(&app, &main.id).await, ["App", "App-b"]);
    let error = app.local_changes(&main.id, &tree).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::RepoChanged, "不显示别的仓库的改动");

    let saved = app.overview().await.unwrap().bookmarks[0].id.clone();
    app.delete_bookmark(&saved).await.unwrap();
    assert_eq!(codes(&scan(&app, &root).await), []);
    assert_eq!(folders(&app, &main.id).await, ["App"]);
    project_at(&app, "App-b").await;
}

/// 工作树的目录改由另一个仓库使用，两个仓库都已许可。
#[tokio::test]
async fn a_worktree_folder_can_move_between_repositories() {
    let bench = Bench::new();
    let one = bench.repo("One");
    one.commit("一", &[("a.txt", "1\n")]);
    let two = bench.repo("Two");
    let head = two.commit("二", &[("b.txt", "2\n")]);
    let shared = one.detached_worktree(&bench.work().join("shared"));

    let app = bench.open();
    let (root, first) = scan_allowing(&app, &bench.work(), "One").await;
    let second = project_at(&app, "Two").await;
    app.set_git_access(&second.id, true).await.unwrap();
    assert_eq!(folders(&app, &first.id).await, ["One", "shared"]);

    let target = shared.dir.to_str().unwrap();
    one.git(&["worktree", "remove", target]);
    two.detached_worktree(&shared.dir);
    let report = scan(&app, &root).await;
    assert_eq!(codes(&report), []);
    assert_eq!(folders(&app, &first.id).await, ["One"]);
    assert_eq!(folders(&app, &second.id).await, ["Two", "shared"]);
    let trees = app.worktrees(&second.id).await.unwrap();
    assert_eq!(trees[1].head.as_ref(), Some(&head));
}

/// 主仓库改了名，链接工作树还指着原来的位置。
#[tokio::test]
async fn a_renamed_repository_takes_its_worktrees_along() {
    let bench = Bench::new();
    let main_repo = bench.repo("App");
    main_repo.commit("一", &[("a.txt", "1\n")]);
    main_repo.detached_worktree(&bench.work().join("App-b"));
    let app = bench.open();
    let (root, main) = scan_allowing(&app, &bench.work(), "App").await;
    let tree = app.worktrees(&main.id).await.unwrap()[1].id.clone();
    bookmark(&app, &main.id, Some(&tree), "留着").await;

    let renamed = bench.work().join("App-new");
    std::fs::rename(&main_repo.dir, &renamed).unwrap();
    scan(&app, &root).await;
    let new = project_at(&app, "App-new").await;
    let outcome = app.set_git_access(&new.id, true).await.unwrap();
    assert!(outcome.issue.is_none(), "{:?}", outcome.issue);
    // 链接工作树上有书签，先留在原来的项目里，并说明它在哪里。
    assert_eq!(folders(&app, &new.id).await, ["App-new"]);
    let held = app.worktrees_held(&new.id);
    assert_eq!(held.len(), 1);
    assert!(held[0].path.ends_with("App-b"));
    assert_eq!(held[0].project_id, main.id);

    app.relocate_project(&main.id, &root, "App-new")
        .await
        .unwrap();
    assert_eq!(app.projects().await.unwrap().len(), 1);
    assert_eq!(folders(&app, &main.id).await, ["App-new", "App-b"]);
    assert!(app.worktrees_held(&main.id).is_empty());
    // Git 修好指向之后，链接工作树也能继续查询。
    git_in(&renamed, &["worktree", "repair"]);
    app.worktree_status(&main.id, &tree).await.unwrap();
}

/// 数据目录放在别处的仓库。Git 会把数据目录当成主工作树列出来。
#[tokio::test]
async fn a_repository_with_its_data_elsewhere_has_the_right_worktrees() {
    for data in ["数据", "../数据"] {
        let bench = Bench::new();
        let dir = bench.work().join("App");
        std::fs::create_dir_all(&dir).unwrap();
        let data = bench.work().join(data);
        let data = format!("--separate-git-dir={}", data.to_str().unwrap());
        git_in(
            &dir,
            &["init", "--quiet", "--initial-branch=main", &data[..]],
        );
        let main_repo = Repo { dir };
        let head = main_repo.commit("一", &[("a.txt", "1\n")]);
        main_repo.detached_worktree(&bench.work().join("App-b"));

        let app = bench.open();
        let (root, main) = scan_allowing(&app, &bench.work(), "App").await;
        assert_eq!(folders(&app, &main.id).await, ["App", "App-b"]);
        assert!(app.worktrees_outside(&main.id).is_empty());
        let trees = app.worktrees(&main.id).await.unwrap();
        assert_eq!(trees[0].branch.as_deref(), Some("main"));
        assert_eq!(trees[0].head.as_ref(), Some(&head));
        main_repo.write("a.txt", "改动\n");
        for (tree, files) in trees.iter().zip([1, 0]) {
            let status = app.worktree_status(&main.id, &tree.id).await.unwrap();
            assert_eq!(status.summary.files, files);
        }
        assert_eq!(codes(&scan(&app, &root).await), []);
    }
}

/// 目录只改了大小写，登记过的位置一起改写，编号和绑定都不变。
#[tokio::test]
async fn every_recorded_location_follows_a_change_of_case() {
    let bench = Bench::new();
    let main_repo = bench.repo("App");
    let head = main_repo.commit("一", &[("a.txt", "1\n")]);
    main_repo.detached_worktree(&bench.work().join("App-b"));
    let review = format!("App-review-{}", short(&head));
    bench.folder(&review, &["报告.md"]);
    {
        let app = bench.open();
        let (_, main) = scan_allowing(&app, &bench.work(), "App").await;
        let trees = app.worktrees(&main.id).await.unwrap();
        bookmark(&app, &main.id, Some(&trees[1].id), "留着").await;
    }

    let store = ProjectStore::open(&bench.database()).unwrap();
    let before = store.catalog().await.unwrap();
    let work = before.roots[0].key.clone();
    let renamed = work.parent().unwrap().child("Work");
    store
        .follow_case(vec![
            (work.clone(), renamed.clone()),
            (work.child("App"), renamed.child("APP")),
        ])
        .await
        .unwrap();

    let after = store.catalog().await.unwrap();
    let names = |keys: Vec<&PathKey>| -> Vec<String> {
        let names = keys.iter().map(|key| renamed.relative(key).unwrap());
        names.collect()
    };
    assert_eq!(
        names(after.places().collect()),
        ["", "APP", "APP", "App-b", &review[..]]
    );
    let main = &after.projects[0];
    assert_eq!(main.id, before.projects[0].id);
    assert!(main.display_path.ends_with("APP"));
    assert_eq!(
        store.common_dir(&main.id).await.unwrap(),
        Some(renamed.child("APP").child(".git"))
    );
    let ids = |catalog: &Catalog| -> Vec<WorktreeId> {
        let trees = catalog.worktrees.iter();
        trees.map(|tree| tree.id.clone()).collect()
    };
    assert_eq!(ids(&after), ids(&before));
    assert_eq!(after.bookmarks, before.bookmarks);
}

/// 真的给目录改大小写。只有不区分大小写的系统才会出现这种情况。
#[cfg(any(windows, target_os = "macos"))]
#[tokio::test]
async fn changing_only_the_letter_case_keeps_everything_in_place() {
    use devdock_core::adapters::sqlite::ReviewDecision;
    use devdock_core::domain::material::LinkState;

    let bench = Bench::new();
    let main_repo = bench.repo("App");
    let head = main_repo.commit("一", &[("a.txt", "1\n")]);
    main_repo.detached_worktree(&bench.work().join("App-b"));
    let review = format!("App-review-{}", short(&head));
    bench.folder(&review, &["报告.md"]);
    let app = bench.open();
    let (root, main) = scan_allowing(&app, &bench.work(), "App").await;
    let trees = app.worktrees(&main.id).await.unwrap();
    bookmark(&app, &main.id, Some(&trees[1].id), "留着").await;
    let link = material(&app, &main.id, &review).await;
    let decision = ReviewDecision::Confirm { oid: head };
    app.review_material(&main.id, &link.material_id, seen(&link), decision)
        .await
        .unwrap();

    let rename = |from: &str, to: &str| {
        std::fs::rename(bench.work().join(from), bench.work().join(to)).unwrap();
    };
    rename("App", "app");
    rename("App-b", "APP-B");
    rename(&review, &review.to_uppercase());
    // 改名之后先切回窗口，再轮到扫描。
    assert_eq!(app.refresh_project(&main.id).await.unwrap(), main.id);
    assert_eq!(folders(&app, &main.id).await, ["app", "APP-B"]);

    std::fs::rename(bench.work(), bench.outside("WORK")).unwrap();
    let report = scan(&app, &root).await;
    assert_eq!(codes(&report), []);
    assert!(report.missing.is_empty(), "{:?}", report.missing);
    assert!(app.worktrees_outside(&main.id).is_empty());
    assert_eq!(app.projects().await.unwrap().len(), 1);
    let now = app.worktrees(&main.id).await.unwrap();
    for (old, new) in trees.iter().zip(&now) {
        assert_eq!(old.id, new.id);
        app.worktree_status(&main.id, &new.id).await.unwrap();
    }
    let links = app.materials(&main.id).await.unwrap();
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].material_id, link.material_id);
    assert_eq!(links[0].state, LinkState::Confirmed);
    assert!(app.roots().await.unwrap()[0].display_path.ends_with("WORK"));

    // 再次添加同一个工作区，不会多出一个。
    std::fs::rename(bench.outside("WORK"), bench.work()).unwrap();
    let again = app.add_root(&bench.work()).await.unwrap();
    assert_eq!(again.id, root);
    assert_eq!(app.roots().await.unwrap().len(), 1);
}
