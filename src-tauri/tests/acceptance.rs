//! 设计稿中的验收用例：G1–G4、M1 和 D1。

mod support;

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use devdock_core::adapters::fs::discover::SkipReason;
use devdock_core::adapters::git::{GitCli, GitReader};
use devdock_core::adapters::sqlite::{LinkSeen, ReviewDecision};
use devdock_core::app::{Completeness, MissingKind, ScanEvent};
use devdock_core::domain::catalog::GitAccess;
use devdock_core::domain::marker::Marker;
use devdock_core::domain::material::LinkState;
use devdock_core::domain::oid::Oid;
use devdock_core::{ErrorCode, sample};
use support::*;

/// 在目录之间建立链接。Windows 上用无需管理员权限的目录联接。
fn link_dir(target: &Path, link: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
    #[cfg(windows)]
    {
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .args([link, target])
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success());
    }
}

/// 收回或恢复列出目录内容的权限。
fn set_listable(dir: &Path, listable: bool) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = if listable { 0o755 } else { 0o000 };
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode)).unwrap();
    }
    #[cfg(windows)]
    {
        // S-1-1-0 是 Everyone，用编号避免受系统语言影响。
        let change = if listable {
            ["/remove:d", "*S-1-1-0"]
        } else {
            ["/deny", "*S-1-1-0:(RD)"]
        };
        let status = std::process::Command::new("icacls")
            .arg(dir)
            .args(change)
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success());
    }
}

#[tokio::test]
async fn g1_seven_folder_sample_is_grouped_as_designed() {
    let bench = Bench::new();
    let git = GitCli::detect();
    let workspace = bench.outside("sample");
    let service = env!("CARGO_BIN_EXE_harbor-demo").as_ref();
    sample::generate(git.program().unwrap(), Some(service), &workspace).unwrap();
    let app = bench.open();
    sample::register(&app, &workspace).await.unwrap();

    let project = project_at(&app, "HarborAPI").await;
    let worktrees = app.worktrees(&project.id).await.unwrap();
    assert_eq!(worktrees.len(), 1);
    let head = worktrees[0].head.clone().unwrap();
    let links = app.materials(&project.id).await.unwrap();
    assert_eq!(links.len(), 6);
    assert_eq!(links.iter().filter(|link| link.oid.is_some()).count(), 5);
    assert_eq!(
        links
            .iter()
            .filter(|link| link.oid.as_ref() == Some(&head))
            .count(),
        2,
        "第五轮和第六轮指向同一提交，但保持两条"
    );
    let lost = links.iter().find(|link| link.oid.is_none()).unwrap();
    assert!(lost.key.name().ends_with(&lost.hint));

    // 比较结果与设计稿的演示一致。
    let mut totals = Vec::new();
    for link in links.iter().filter(|link| link.oid.is_some()) {
        let oid = link.oid.as_ref().unwrap();
        let found = compare(&app, &project.id, oid, &head).await.unwrap().totals;
        assert_eq!(found.binary, 0);
        totals.push((found.files, found.added, found.deleted));
    }
    totals.sort_unstable();
    assert_eq!(
        totals,
        [
            (0, 0, 0),
            (0, 0, 0),
            (25, 1024, 276),
            (35, 3137, 493),
            (37, 4909, 475)
        ]
    );
    let clean = app
        .local_changes(&project.id, &worktrees[0].id)
        .await
        .unwrap();
    assert_eq!(clean.summary.files, 0, "新生成的样例没有本地改动");

    // 两个普通目录可以登记，但没有任何 Git 信息。
    for (name, marker) in [("MapGarden", Marker::Web), ("FieldNotes", Marker::Docs)] {
        let plain = project_at(&app, name).await;
        assert!(!plain.markers.contains(&Marker::Git), "{name}");
        if name == "MapGarden" {
            assert!(plain.markers.contains(&marker));
        }
        assert!(app.worktrees(&plain.id).await.unwrap().is_empty());
    }
    let report = scan(&app, &project.root_id).await;
    assert_eq!(report.projects.len(), 3, "登记过的目录按项目列出");
    assert_eq!(report.folders.len(), 6, "只剩六个资料目录");
    assert!(
        report
            .folders
            .iter()
            .all(|folder| !folder.material_of.is_empty())
    );
}

#[tokio::test]
async fn g1_sample_never_overwrites_existing_files() {
    let bench = Bench::new();
    let folder = bench.folder("已有内容", &["重要.txt"]);
    let git = GitCli::detect();
    let error = sample::generate(git.program().unwrap(), None, &folder).unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidInput);
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
}

#[tokio::test]
async fn g1_sample_leaves_a_real_project_with_the_same_name_alone() {
    // 数据文件里已经有一个同名的真实项目，用户没有许可读取它。
    let bench = Bench::new();
    let repo = bench.repo(sample::HARBOR);
    repo.commit("一", &[("go.mod", "module real\n")]);
    let git = RecordingGit::new();
    let app = bench.open_with(git.clone());
    let root = add_root(&app, &bench.work()).await;
    scan(&app, &root).await;
    let real = project_at(&app, sample::HARBOR).await.id;
    app.set_git_access(&real, false).await.unwrap();
    let before = git.dirs().len();

    let workspace = bench.outside("sample");
    sample::generate(git.program().unwrap(), None, &workspace).unwrap();
    sample::register(&app, &workspace).await.unwrap();

    let real = app.project(&real).await.unwrap();
    assert_eq!(real.git_access, GitAccess::Denied);
    assert!(app.task_board(&real.id).await.unwrap().tasks.is_empty());
    assert!(app.worktrees(&real.id).await.unwrap().is_empty());
    let queried = git.dirs().split_off(before);
    assert!(!queried.is_empty());
    assert!(
        queried
            .iter()
            .all(|dir| !dir.starts_with(real.key.as_path())),
        "{queried:?}"
    );
    // 样例自己的那一个照常可用。
    let projects = app.projects().await.unwrap();
    let mut others = projects.into_iter().filter(|other| other.id != real.id);
    let shown = others
        .find(|other| other.key.name() == sample::HARBOR)
        .unwrap();
    assert_eq!(shown.git_access, GitAccess::Allowed);
    assert_eq!(app.task_board(&shown.id).await.unwrap().tasks.len(), 3);
}

#[tokio::test]
async fn g2_clones_with_the_same_remote_stay_separate() {
    let bench = Bench::new();
    let origin = Bench::new();
    let source = origin.repo("source");
    let head = source.commit("一", &[("a.txt", "1\n")]);
    let url = source.dir.to_str().unwrap();
    for name in ["App", "App-clone"] {
        git_in(&bench.work(), &["clone", "--quiet", url, name]);
    }
    let folder = format!("App-review-{}", short(&head));
    bench.folder(&folder, &["报告.md"]);

    let app = bench.open();
    let root = add_root(&app, &bench.work()).await;
    scan(&app, &root).await;
    for name in ["App", "App-clone"] {
        let project = project_at(&app, name).await;
        app.set_git_access(&project.id, true).await.unwrap();
    }
    let (one, two) = (
        project_at(&app, "App").await,
        project_at(&app, "App-clone").await,
    );
    assert_ne!(one.id, two.id);
    for project in [&one, &two] {
        assert_eq!(app.worktrees(&project.id).await.unwrap().len(), 1);
    }
    // 名称只在 App 的边界上匹配，两个克隆都有这个提交也不会重复关联。
    assert_eq!(app.materials(&one.id).await.unwrap().len(), 1);
    assert!(app.materials(&two.id).await.unwrap().is_empty());
}

#[tokio::test]
async fn g2_linked_worktrees_found_first_are_folded_into_one_project() {
    let bench = Bench::new();
    let outside = bench.outside("别处的主仓库");
    let main = Repo::init(outside.clone());
    main.commit("一", &[("a.txt", "1\n")]);
    main.detached_worktree(&bench.work().join("App-one"));
    main.detached_worktree(&bench.work().join("App-two"));

    let app = bench.open();
    let root = add_root(&app, &bench.work()).await;
    let report = scan(&app, &root).await;
    assert_eq!(
        report.projects.len(),
        2,
        "主仓库不在工作区内，许可前无法确认归属"
    );

    let (one, two) = (
        project_at(&app, "App-one").await,
        project_at(&app, "App-two").await,
    );
    app.set_git_access(&one.id, true).await.unwrap();
    let projects = app.projects().await.unwrap();
    assert_eq!(projects.len(), 1, "核实为同一仓库后只保留一个项目");
    assert_eq!(projects[0].id, one.id);
    assert_eq!(
        app.project(&two.id).await.unwrap_err().code,
        ErrorCode::NotFound
    );
    assert_eq!(app.worktrees(&one.id).await.unwrap().len(), 2);

    // 主工作树在工作区之外，只显示位置。
    let listed = app.worktrees_outside(&one.id);
    assert_eq!(listed.len(), 1);
    assert!(listed[0].contains("别处的主仓库"));

    let report = scan(&app, &root).await;
    assert_eq!(report.projects.len(), 1, "重扫不会再次拆开");
}

#[tokio::test]
async fn g3_unusual_names_links_and_nesting_are_bounded() {
    let bench = Bench::new();
    let spaced = bench.repo("我的 项目 (一)");
    let head = spaced.commit("一", &[("说明 文档.txt", "1\n")]);
    let folder = format!("我的 项目 (一) 验收 {}", short(&head));
    bench.folder(&folder, &["报告.md"]);
    // 第二级能发现，第三级超出默认深度。
    bench.folder("客户/甲方/深处", &["go.mod"]);
    bench.folder("客户/乙方", &["package.json"]);
    bench.folder("node_modules/left-pad", &["package.json"]);
    bench.folder("target/debug", &["Cargo.toml"]);
    bench.folder(".cache/tool", &["package.json"]);
    // 目录联接：一个指回工作区自身，一个指向工作区之外。
    let secret = bench.outside("私人目录");
    std::fs::create_dir(&secret).unwrap();
    std::fs::write(secret.join("package.json"), "{}").unwrap();
    link_dir(&bench.work(), &bench.work().join("回环"));
    link_dir(&secret, &bench.work().join("外部联接"));

    let app = bench.open();
    let (root, project) = scan_allowing(&app, &bench.work(), "我的 项目 (一)").await;
    let report = scan(&app, &root).await;
    assert_eq!(
        report.completeness,
        Completeness::Complete,
        "{:?}",
        report.issues
    );
    let mut found: Vec<_> = report
        .projects
        .iter()
        .map(|item| item.rel.as_str())
        .collect();
    found.sort_unstable();
    assert_eq!(found, ["客户/乙方", "我的 项目 (一)"]);

    let reason = |rel: &str| {
        let item = report.skipped.iter().find(|item| item.rel == rel);
        item.unwrap_or_else(|| panic!("{rel}：{:?}", report.skipped))
            .reason
    };
    assert_eq!(reason("node_modules"), SkipReason::Dependencies);
    assert_eq!(reason("target"), SkipReason::BuildOutput);
    assert_eq!(reason(".cache"), SkipReason::Hidden);
    assert_eq!(reason("回环"), SkipReason::Link);
    assert_eq!(reason("外部联接"), SkipReason::Link);

    let link = material(&app, &project.id, &folder).await;
    assert_eq!(link.oid.as_ref(), Some(&head));
    assert!(link.display_path.ends_with(&folder), "保留路径原貌");
}

/// 换过图标的目录可能带着系统属性，但没有藏起来。
#[cfg(windows)]
#[tokio::test]
async fn g3_only_folders_marked_hidden_are_skipped() {
    let bench = Bench::new();
    for (name, attribute) in [("藏起来的", "+h"), ("换过图标的", "+s")] {
        let dir = bench.folder(name, &["go.mod"]);
        let mut command = std::process::Command::new("attrib");
        assert!(command.arg(attribute).arg(dir).status().unwrap().success());
    }
    let app = bench.open();
    let root = add_root(&app, &bench.work()).await;
    let report = scan(&app, &root).await;
    let projects: Vec<_> = report.projects.iter().map(|it| it.rel.as_str()).collect();
    assert_eq!(projects, ["换过图标的"]);
    let skipped: Vec<_> = report.skipped.iter().map(|it| it.rel.as_str()).collect();
    assert_eq!(skipped, ["藏起来的"]);
}

#[tokio::test]
async fn g3_worktrees_outside_the_root_are_only_mentioned() {
    let bench = Bench::new();
    let repo = bench.repo("App");
    repo.commit("一", &[("a.txt", "1\n")]);
    repo.detached_worktree(&bench.outside("外面的工作树"));

    let git = RecordingGit::new();
    let app = bench.open_with(git.clone());
    let (root, project) = scan_allowing(&app, &bench.work(), "App").await;
    scan(&app, &root).await;
    assert_eq!(app.worktrees(&project.id).await.unwrap().len(), 1);
    assert_eq!(app.worktrees_outside(&project.id).len(), 1);
    assert!(
        git.dirs().iter().all(|dir| dir.ends_with("App")),
        "没有在工作区之外运行查询：{:?}",
        git.dirs()
    );

    // 添加它所在的目录后才纳入。
    add_root(&app, &bench.outside("外面的工作树")).await;
    app.refresh_project(&project.id).await.unwrap();
    assert_eq!(app.worktrees(&project.id).await.unwrap().len(), 2);
    assert!(app.worktrees_outside(&project.id).is_empty());
}

/// CI 的临时目录在 C 盘，编译结果在 D 盘。只有一个盘的电脑上，这里就是两个普通的工作区。
#[tokio::test]
async fn g3_worktrees_on_two_drives_stay_in_one_project() {
    let bench = Bench::new();
    let elsewhere = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let repo = bench.repo("App");
    repo.commit("一", &[("a.txt", "1\n")]);
    let hotfix = repo.detached_worktree(&elsewhere.path().join("App-hotfix"));
    hotfix.write("a.txt", "2\n");

    let app = bench.open();
    let (home, project) = scan_allowing(&app, &bench.work(), "App").await;
    let away = add_root(&app, elsewhere.path()).await;
    for root in [&away, &home, &away] {
        scan(&app, root).await;
        assert_eq!(app.projects().await.unwrap().len(), 1);
    }
    let trees = app.worktrees(&project.id).await.unwrap();
    assert_eq!(trees.len(), 2);
    assert!(app.worktrees_outside(&project.id).is_empty());
    for tree in trees {
        let changes = app.local_changes(&project.id, &tree.id).await.unwrap();
        let expected = usize::from(tree.display_path.ends_with("App-hotfix"));
        assert_eq!(changes.summary.files, expected, "{}", tree.display_path);
    }
}

#[tokio::test]
async fn g3_unreadable_folders_are_explained() {
    let bench = Bench::new();
    bench.folder("可读", &["go.mod"]);
    let locked = bench.folder("无权限", &["go.mod"]);
    set_listable(&locked, false);
    if std::fs::read_dir(&locked).is_ok() {
        set_listable(&locked, true);
        assert!(std::env::var_os("CI").is_none(), "CI 上不能跳过这一项");
        eprintln!("当前用户不受目录权限限制，跳过。");
        return;
    }
    let app = bench.open();
    let root = add_root(&app, &bench.work()).await;
    let report = scan(&app, &root).await;
    set_listable(&locked, true);
    assert_eq!(report.completeness, Completeness::Partial);
    assert_eq!(report.issues.len(), 1);
    assert_eq!(report.issues[0].rel, "无权限");
    assert_eq!(report.issues[0].code, ErrorCode::AccessDenied);
    assert_eq!(report.projects.len(), 1);
}

#[tokio::test]
async fn g4_nothing_runs_before_permission() {
    let bench = Bench::new();
    let repo = bench.repo("App");
    let head = repo.commit("一", &[("a.txt", "1\n")]);
    bench.folder(&format!("App-review-{}", short(&head)), &["报告.md"]);

    let git = RecordingGit::new();
    let app = bench.open_with(git.clone());
    let root = add_root(&app, &bench.work()).await;
    scan(&app, &root).await;
    let project = project_at(&app, "App").await;
    assert_eq!(project.git_access, GitAccess::Ask);
    assert_eq!(
        compare(&app, &project.id, &head, &head)
            .await
            .unwrap_err()
            .code,
        ErrorCode::GitNotAllowed
    );
    assert!(app.materials(&project.id).await.unwrap().is_empty());

    app.set_git_access(&project.id, false).await.unwrap();
    scan(&app, &root).await;
    assert!(
        git.dirs().is_empty(),
        "未许可时没有任何 Git 命令：{:?}",
        git.dirs()
    );

    app.set_git_access(&project.id, true).await.unwrap();
    assert!(!git.dirs().is_empty());
    assert_eq!(app.materials(&project.id).await.unwrap().len(), 1);
}

#[tokio::test]
async fn g4_missing_git_keeps_everything_else_working() {
    let bench = Bench::new();
    bench.repo("App").commit("一", &[("a.txt", "1\n")]);
    bench.folder("笔记", &["想法.md"]);
    bench.folder("笔记/旧稿", &["草稿.md"]);
    let app = bench.open_with(no_git());
    let root = add_root(&app, &bench.work()).await;
    let report = scan(&app, &root).await;
    assert_eq!(report.projects.len(), 1);

    let project = project_at(&app, "App").await;
    let outcome = app.set_git_access(&project.id, true).await.unwrap();
    assert_eq!(outcome.issue.unwrap().code, ErrorCode::GitMissing);
    let report = scan(&app, &root).await;
    assert_eq!(report.completeness, Completeness::Partial);
    assert_eq!(report.issues[0].code, ErrorCode::GitMissing);

    assert_eq!(report.folders.len(), 2);

    let plain = app.register_folder(&root, "笔记").await.unwrap();
    assert_eq!(plain.name, "笔记");
    assert_eq!(app.projects().await.unwrap().len(), 2);
    let report = scan(&app, &root).await;
    assert_eq!(report.projects.len(), 2);
    assert!(report.folders.is_empty(), "已登记项目里的目录不再单独列出");
}

#[tokio::test]
async fn g4_empty_and_detached_repositories_are_distinct() {
    let bench = Bench::new();
    let empty = bench.repo("空仓库");
    empty.write("草稿.txt", "还没有提交\n");
    let detached = bench.repo("分离");
    let head = detached.commit("一", &[("a.txt", "1\n")]);
    detached.git(&["checkout", "--quiet", "--detach"]);

    let app = bench.open();
    let (_, project) = scan_allowing(&app, &bench.work(), "空仓库").await;
    let worktree = &app.worktrees(&project.id).await.unwrap()[0];
    assert_eq!(
        (worktree.branch.as_deref(), &worktree.head),
        (Some("main"), &None)
    );
    let changes = app.local_changes(&project.id, &worktree.id).await.unwrap();
    assert_eq!((changes.head, changes.summary.untracked), (None, 1));

    let project = project_at(&app, "分离").await;
    app.set_git_access(&project.id, true).await.unwrap();
    let worktree = &app.worktrees(&project.id).await.unwrap()[0];
    assert_eq!(
        (&worktree.branch, worktree.head.as_ref()),
        (&None, Some(&head))
    );
}

/// 固定内容、作者和时间后，这些提交的编号也固定，其中两组的前 7 位真实相同。
fn colliding_commit(repo: &Repo, message: &str) -> String {
    let tree = repo.git(&["write-tree"]);
    let mut command = std::process::Command::new("git");
    command
        .current_dir(&repo.dir)
        .args(["commit-tree", &tree, "-m", message]);
    for role in ["AUTHOR", "COMMITTER"] {
        command
            .env(format!("GIT_{role}_NAME"), "Demo")
            .env(format!("GIT_{role}_EMAIL"), "demo@example.invalid")
            .env(format!("GIT_{role}_DATE"), "1700000000 +0000");
    }
    let output = command.output().unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

#[tokio::test]
async fn g4_colliding_short_ids_are_left_to_the_user() {
    let bench = Bench::new();
    let repo = bench.repo("App");
    let (one, two) = (
        colliding_commit(&repo, "n41"),
        colliding_commit(&repo, "n9635"),
    );
    assert_eq!(one[..7], two[..7], "两个提交的短号相同");
    let commit = colliding_commit(&repo, "n55825");
    repo.write("b400", "b400\n");
    let blob = repo.git(&["hash-object", "-w", "b400"]);
    assert_eq!(commit[..7], blob[..7], "提交和文件内容的短号相同");
    for prefix in [&one[..7], &commit[..7]] {
        bench.folder(&format!("App-review-{prefix}"), &["报告.md"]);
    }

    let app = bench.open();
    let (_, project) = scan_allowing(&app, &bench.work(), "App").await;
    let links = app.materials(&project.id).await.unwrap();
    assert_eq!(links.len(), 2);
    assert!(
        links.iter().all(|link| link.oid.is_none()),
        "不能唯一解析时不绑定"
    );

    // 用户选定完整编号后可以确认。
    let link = material(&app, &project.id, &format!("App-review-{}", &one[..7])).await;
    let oid = Oid::parse(&two).unwrap();
    let confirmed = app
        .review_material(
            &project.id,
            &link.material_id,
            seen(&link),
            ReviewDecision::Confirm { oid: oid.clone() },
        )
        .await
        .unwrap();
    assert_eq!(
        (confirmed.state, confirmed.oid),
        (LinkState::Confirmed, Some(oid))
    );
}

#[tokio::test]
async fn m1_reviews_are_rechecked_before_writing() {
    let bench = Bench::new();
    let repo = bench.repo("App");
    let head = repo.commit("一", &[("a.txt", "1\n")]);
    let name = format!("App-review-{}", short(&head));
    let folder = bench.folder(&name, &["报告.md"]);
    let app = bench.open();
    let (root, project) = scan_allowing(&app, &bench.work(), "App").await;
    let link = material(&app, &project.id, &name).await;
    let review = async |seen: LinkSeen, decision: ReviewDecision| {
        app.review_material(&project.id, &link.material_id, seen, decision)
            .await
    };

    // 本地不存在的提交。
    let unknown = Oid::parse(&"ab".repeat(20)).unwrap();
    let error = review(seen(&link), ReviewDecision::Confirm { oid: unknown }).await;
    assert_eq!(error.unwrap_err().code, ErrorCode::UnknownRev);

    // 界面停留在旧状态时不能覆盖新决定。
    review(seen(&link), ReviewDecision::Ignore).await.unwrap();
    let confirm = ReviewDecision::Confirm { oid: head.clone() };
    let error = review(seen(&link), confirm.clone()).await.unwrap_err();
    assert_eq!((error.code, error.retryable), (ErrorCode::Stale, true));
    let ignored = material(&app, &project.id, &name).await;
    assert_eq!(ignored.state, LinkState::Ignored);

    // 恢复后可以确认，再撤销。
    let reopened = review(seen(&ignored), ReviewDecision::Reopen)
        .await
        .unwrap();
    assert_eq!(
        (reopened.state, &reopened.oid),
        (LinkState::Candidate, &Some(head))
    );
    let confirmed = review(seen(&reopened), confirm.clone()).await.unwrap();
    let reopened = review(seen(&confirmed), ReviewDecision::Reopen)
        .await
        .unwrap();

    // 目录被移走后不能确认，扫描报告会说明，记录保留。
    std::fs::rename(&folder, bench.outside("移走了")).unwrap();
    let error = review(seen(&reopened), confirm).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::PathMissing);
    let report = scan(&app, &root).await;
    assert_eq!(report.missing.len(), 1);
    assert_eq!(report.missing[0].kind, MissingKind::Material);
    assert_eq!(app.materials(&project.id).await.unwrap().len(), 1);
}

#[tokio::test]
async fn d1_cancelled_scans_only_touch_what_was_verified() {
    let bench = Bench::new();
    let repo = bench.repo("App");
    let head = repo.commit("一", &[("a.txt", "1\n")]);
    let name = format!("App-review-{}", short(&head));
    bench.folder(&name, &["报告.md"]);
    let app = Arc::new(bench.open());
    let (root, project) = scan_allowing(&app, &bench.work(), "App").await;
    let link = material(&app, &project.id, &name).await;
    app.review_material(
        &project.id,
        &link.material_id,
        seen(&link),
        ReviewDecision::Confirm { oid: head },
    )
    .await
    .unwrap();
    let before = app.roots().await.unwrap()[0].scanned_ms;
    assert!(before.is_some());

    let (handle, target) = (Arc::clone(&app), root.clone());
    let report = app
        .scan_root(
            &root,
            Arc::new(move |event| {
                if matches!(event, ScanEvent::Started { .. }) {
                    handle.cancel_scan(&target);
                }
            }),
        )
        .await
        .unwrap();
    assert_eq!(report.completeness, Completeness::Cancelled);
    assert!(report.missing.is_empty(), "没扫到不等于已删除");
    assert_eq!(
        app.roots().await.unwrap()[0].scanned_ms,
        before,
        "不冒充刚刚核对过"
    );
    assert_eq!(app.projects().await.unwrap().len(), 1);
    assert_eq!(
        material(&app, &project.id, &name).await.state,
        LinkState::Confirmed
    );
}

#[tokio::test]
async fn d1_failed_writes_are_reported_and_can_be_retried() {
    let bench = Bench::new();
    let repo = bench.repo("App");
    let head = repo.commit("一", &[("a.txt", "1\n")]);
    let name = format!("App-review-{}", short(&head));
    bench.folder(&name, &["报告.md"]);
    let app = bench.open();
    let (_, project) = scan_allowing(&app, &bench.work(), "App").await;
    let link = material(&app, &project.id, &name).await;
    let confirm = ReviewDecision::Confirm { oid: head };

    let blocker = rusqlite::Connection::open(bench.database()).unwrap();
    blocker.execute_batch("BEGIN IMMEDIATE").unwrap();
    let error = app
        .review_material(&project.id, &link.material_id, seen(&link), confirm.clone())
        .await
        .unwrap_err();
    assert_eq!(
        (error.code, error.retryable),
        (ErrorCode::StoreFailed, true)
    );
    assert_eq!(
        material(&app, &project.id, &name).await.state,
        LinkState::Candidate
    );

    blocker.execute_batch("ROLLBACK").unwrap();
    app.review_material(&project.id, &link.material_id, seen(&link), confirm)
        .await
        .unwrap();
    assert_eq!(
        material(&app, &project.id, &name).await.state,
        LinkState::Confirmed
    );
}

#[tokio::test]
async fn d1_late_results_cannot_replace_newer_ones() {
    let bench = Bench::new();
    let repo = bench.repo("App");
    let old = repo.commit("旧", &[("a.txt", "1\n")]);
    let git = RecordingGit::new();
    let app = Arc::new(bench.open_with(git.clone()));
    let (root, project) = scan_allowing(&app, &bench.work(), "App").await;
    let head = async || app.worktrees(&project.id).await.unwrap()[0].head.clone();
    assert_eq!(head().await.as_ref(), Some(&old));

    // 第一轮读到旧 HEAD 后停住，期间仓库前进，第二轮先完成。
    git.hold_next_listing.store(true, Ordering::SeqCst);
    let slow = tokio::spawn({
        let (app, root) = (Arc::clone(&app), root.clone());
        async move { app.scan_root(&root, Arc::new(|_| {})).await }
    });
    git.held.notified().await;
    let new = repo.commit("新", &[("a.txt", "2\n")]);
    scan(&app, &root).await;
    assert_eq!(head().await.as_ref(), Some(&new));

    git.release.notify_one();
    let error = slow.await.unwrap().unwrap_err();
    assert_eq!(error.code, ErrorCode::Cancelled);
    assert_eq!(head().await.as_ref(), Some(&new), "迟到的旧结果没有写入");
}
