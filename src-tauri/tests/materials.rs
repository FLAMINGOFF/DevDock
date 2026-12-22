//! 重扫时怎样处理已有的资料：用户整理过的一直保留，自动建议跟着磁盘上的实际情况走。

mod support;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use devdock_core::adapters::sqlite::{ProjectEdit, ReviewDecision};
use devdock_core::app::{BookmarkDraft, Completeness, MaterialView, RegisteredAs};
use devdock_core::domain::ids::{MaterialId, ProjectId, RootId};
use devdock_core::domain::material::LinkState;
use devdock_core::domain::oid::Oid;
use devdock_core::{App, ErrorCode};
use support::*;

const CANDIDATE: LinkState = LinkState::Candidate;

async fn attach(app: &App, project: &ProjectId, root: &RootId, name: &str) -> MaterialId {
    let added = app.attach_material(project, root, name, None).await;
    added.unwrap_or_else(|error| panic!("{name}：{error}"))
}

async fn review(app: &App, project: &ProjectId, name: &str, decision: ReviewDecision) {
    let link = material(app, project, name).await;
    app.review_material(project, &link.material_id, seen(&link), decision)
        .await
        .unwrap();
}

/// 项目的全部资料，依次是目录名、状态和是否手工添加。
async fn listed(app: &App, project: &ProjectId) -> Vec<(String, LinkState, bool)> {
    let links = app.materials(project).await.unwrap().into_iter();
    links
        .map(|link| (link.key.name().to_owned(), link.state, link.manual))
        .collect()
}

async fn allow(app: &App, name: &str) -> ProjectId {
    let project = project_at(app, name).await.id;
    let outcome = app.set_git_access(&project, true).await.unwrap();
    assert!(outcome.issue.is_none(), "{:?}", outcome.issue);
    outcome.project_id
}

async fn view(app: &App, project: &ProjectId, name: &str) -> MaterialView {
    let materials = app.project_view(project).await.unwrap().materials;
    let mut found = materials.into_iter().filter(|item| item.folder == name);
    found
        .next()
        .unwrap_or_else(|| panic!("没有找到资料 {name}"))
}

/// 只有这个仓库才有的提交，短号同时含有数字和字母。这样的短号即使解析不到，也足以成为建议。
fn distinctive_commit(repo: &Repo) -> Oid {
    // 内容和时间都相同的提交，编号也相同，所以写上仓库的位置。
    let place = repo.dir.display();
    let mut commits = (0..).map(|number| repo.commit(&format!("{place} {number}"), &[]));
    let mixed = |oid: &Oid| {
        let digits = short(oid).chars().filter(char::is_ascii_digit).count();
        (1..7).contains(&digits)
    };
    commits.find(mixed).unwrap()
}

#[tokio::test]
async fn materials_added_by_hand_stay_until_the_user_decides_otherwise() {
    let bench = Bench::new();
    let repo = bench.repo("App");
    let head = repo.commit("一", &[("a.txt", "1\n")]);
    // 日期、本地没有的短号，以及没有任何线索的名称。
    let absent = format!("App-review-{}", absent_prefix(&repo));
    let names = ["App-backup-20261222", &absent, "会议记录"];
    for name in names {
        bench.folder(name, &["记录.md"]);
    }
    let app = bench.open();
    let (root, project) = scan_allowing(&app, &bench.work(), "App").await;
    let project = project.id;
    // 只有像短号的那一个会成为建议。用户添加之后，它也算手工添加的。
    assert_eq!(
        listed(&app, &project).await,
        [(absent.clone(), CANDIDATE, false)]
    );
    for name in names {
        attach(&app, &project, &root, name).await;
    }

    let pending = names.map(|name| (name.to_owned(), CANDIDATE, true));
    let settled = async |app: &App| {
        scan(app, &root).await;
        assert_eq!(listed(app, &project).await, pending, "重扫之后");
        app.refresh_project(&project).await.unwrap();
        assert_eq!(listed(app, &project).await, pending, "刷新之后");
    };
    settled(&app).await;
    drop(app);
    let app = bench.open();
    settled(&app).await;

    // 确认之后再撤销，仍然是手工添加的那一条。
    for name in names {
        let oid = head.clone();
        review(&app, &project, name, ReviewDecision::Confirm { oid }).await;
        review(&app, &project, name, ReviewDecision::Reopen).await;
        assert_eq!(
            material(&app, &project, name).await.oid.as_ref(),
            Some(&head)
        );
    }
    settled(&app).await;
}

#[tokio::test]
async fn adding_a_known_folder_again_keeps_earlier_decisions() {
    let bench = Bench::new();
    let repo = bench.repo("App");
    let old = repo.commit("一", &[("a.txt", "1\n")]);
    let new = repo.commit("二", &[("a.txt", "2\n")]);
    let name = format!("App-review-{}", short(&old));
    bench.folder(&name, &["报告.md"]);
    let app = bench.open();
    let (root, project) = scan_allowing(&app, &bench.work(), "App").await;
    let project = project.id;

    // 用户改绑过版本。再次添加、又没有选版本时，不能退回待确认。
    let oid = new.clone();
    review(&app, &project, &name, ReviewDecision::Confirm { oid }).await;
    attach(&app, &project, &root, &name).await;
    let link = material(&app, &project, &name).await;
    assert_eq!(
        (link.state, link.oid.as_ref(), link.manual),
        (LinkState::Confirmed, Some(&new), true)
    );

    // 忽略过的重新添加，说明用户又需要它了。
    review(&app, &project, &name, ReviewDecision::Ignore).await;
    scan(&app, &root).await;
    assert_eq!(
        listed(&app, &project).await,
        [(name.clone(), LinkState::Ignored, true)]
    );
    attach(&app, &project, &root, &name).await;
    scan(&app, &root).await;
    let link = material(&app, &project, &name).await;
    assert_eq!((link.state, link.manual), (CANDIDATE, true));
    assert_eq!(link.oid.as_ref(), Some(&old), "待确认的以目录名为准");
}

#[tokio::test]
async fn only_automatic_suggestions_move_to_a_better_match() {
    let bench = Bench::new();
    bench.repo("App").commit("一", &[("a.txt", "1\n")]);
    let head = distinctive_commit(&bench.repo("App-review"));
    // 同时符合两个项目的名称，提交只在后一个仓库里。
    let names = ["一", "二"].map(|copy| format!("App-review-{}-{copy}", short(&head)));
    for name in &names {
        bench.folder(name, &["报告.md"]);
    }
    let app = bench.open();
    let (root, project) = scan_allowing(&app, &bench.work(), "App").await;
    let project = project.id;
    let suggested = names.clone().map(|name| (name, CANDIDATE, false));
    assert_eq!(listed(&app, &project).await, suggested);
    let [auto, kept] = &names;
    attach(&app, &project, &root, kept).await;

    let better = allow(&app, "App-review").await;
    scan(&app, &root).await;
    let found = app.materials(&better).await.unwrap();
    assert_eq!(found.len(), 2);
    assert!(found.iter().all(|link| link.oid.as_ref() == Some(&head)));
    assert_eq!(
        listed(&app, &project).await,
        [(kept.clone(), CANDIDATE, true)],
        "{auto} 的建议转到真正含有提交的仓库，手工添加的留下"
    );
}

#[tokio::test]
async fn one_unreadable_repository_only_affects_its_own_suggestions() {
    let bench = Bench::new();
    let head = distinctive_commit(&bench.repo("App"));
    let other = bench.repo("App-core");
    let other_head = distinctive_commit(&other);
    let folder = |project: &str, label: &str, oid: &Oid| {
        let name = format!("{project}-{label}-{}", short(oid));
        bench.folder(&name, &["报告.md"]);
        name
    };
    let first = folder("App", "review1", &head);
    // 名称同时符合两个项目，属于后一个。
    let shared = folder("App-core", "review1", &other_head);
    let app = bench.open();
    let (root, project) = scan_allowing(&app, &bench.work(), "App").await;
    let (project, neighbour) = (project.id, allow(&app, "App-core").await);
    scan(&app, &root).await;
    let suggested = |name: &str| (name.to_owned(), CANDIDATE, false);
    assert_eq!(listed(&app, &project).await, [suggested(&first)]);
    assert_eq!(listed(&app, &neighbour).await, [suggested(&shared)]);

    // `.git` 还在，但仓库已经损坏。期间两边各多出一份资料。
    std::fs::rename(other.dir.join(".git/HEAD"), bench.outside("HEAD")).unwrap();
    let second = folder("App", "review2", &head);
    let unseen = folder("App-core", "review2", &other_head);
    let report = scan(&app, &root).await;
    assert_eq!(report.completeness, Completeness::Partial);
    let issues: Vec<_> = report.issues.iter().map(|issue| &issue.rel[..]).collect();
    assert_eq!(issues, ["App-core"], "{:?}", report.issues);
    assert_eq!(
        listed(&app, &project).await,
        [suggested(&first), suggested(&second)],
        "健康的项目照常更新，说不清归属的 {unseen} 不算在它名下"
    );
    assert_eq!(listed(&app, &neighbour).await, [suggested(&shared)]);
    // 单独刷新健康的项目也不受影响，损坏的那个由它自己说明。
    app.refresh_project(&project).await.unwrap();
    let error = app.refresh_project(&neighbour).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::NotARepository);
    assert_eq!(listed(&app, &neighbour).await, [suggested(&shared)]);

    // 修好之后，漏掉的那一份归到它真正的项目。
    std::fs::rename(bench.outside("HEAD"), other.dir.join(".git/HEAD")).unwrap();
    assert!(scan(&app, &root).await.issues.is_empty());
    assert_eq!(
        listed(&app, &neighbour).await,
        [suggested(&shared), suggested(&unseen)]
    );
    assert_eq!(listed(&app, &project).await.len(), 2);
}

#[tokio::test]
async fn folders_that_become_projects_are_no_longer_suggested() {
    let bench = Bench::new();
    let repo = bench.repo("App");
    let head = repo.commit("一", &[("a.txt", "1\n")]);
    let labels = ["建议", "手工", "确认", "忽略", "书签"];
    let names = labels.map(|label| format!("App-{label}-{}", short(&head)));
    for name in &names {
        bench.folder(name, &["报告.md"]);
    }
    let app = bench.open();
    let (root, project) = scan_allowing(&app, &bench.work(), "App").await;
    let project = project.id;
    let [auto, manual, confirmed, ignored, marked] = &names;
    attach(&app, &project, &root, manual).await;
    let oid = head.clone();
    review(&app, &project, confirmed, ReviewDecision::Confirm { oid }).await;
    review(&app, &project, ignored, ReviewDecision::Ignore).await;
    let draft = BookmarkDraft {
        id: None,
        project_id: project.clone(),
        worktree_id: None,
        material_id: Some(material(&app, &project, marked).await.material_id),
        file: Some("报告.md".into()),
        task_id: None,
        note: "看到这里".into(),
    };
    app.save_bookmark(draft).await.unwrap();
    assert_eq!(view(&app, &project, auto).await.registered, None);

    for name in &names {
        bench.folder(name, &["go.mod"]);
    }
    let report = scan(&app, &root).await;
    assert_eq!(report.projects.len(), 6, "{:?}", report.projects);
    let mut kept = listed(&app, &project).await;
    kept.sort_by_key(|(name, ..)| names.iter().position(|known| known == name));
    assert_eq!(
        kept,
        [
            (manual.clone(), CANDIDATE, true),
            (confirmed.clone(), LinkState::Confirmed, false),
            (ignored.clone(), LinkState::Ignored, false),
            (marked.clone(), CANDIDATE, false),
        ],
        "只有没有碰过的建议被收回"
    );
    // 留下的那些要提醒用户复核。
    let itself = RegisteredAs {
        project_id: project_at(&app, manual).await.id,
        project: manual.clone(),
        worktree: false,
    };
    let manual = view(&app, &project, manual).await;
    assert!(manual.manual);
    assert_eq!(manual.registered, Some(itself.clone()));
    let detail = app.material_detail(&project, &manual.id).await.unwrap();
    assert_eq!(detail.material.registered, Some(itself.clone()));

    // 从列表移除的项目是用户排除过的误判，不再提醒。
    let hide = ProjectEdit {
        hidden: Some(true),
        ..ProjectEdit::default()
    };
    app.edit_project(&itself.project_id, hide).await.unwrap();
    let manual = view(&app, &project, &manual.folder).await;
    assert_eq!(manual.registered, None);
}

#[tokio::test]
async fn folders_that_become_worktrees_are_no_longer_suggested() {
    let bench = Bench::new();
    let repo = bench.repo("App");
    let head = repo.commit("一", &[("a.txt", "1\n")]);
    let names = ["建议", "确认"].map(|label| format!("App-{label}-{}", short(&head)));
    for name in &names {
        bench.folder(name, &[]);
    }
    let app = bench.open();
    let (root, project) = scan_allowing(&app, &bench.work(), "App").await;
    let project = project.id;
    let [auto, confirmed] = &names;
    let oid = head.clone();
    review(&app, &project, confirmed, ReviewDecision::Confirm { oid }).await;
    assert_eq!(listed(&app, &project).await.len(), 2);

    // Git 可以在空目录里建立工作树。
    for name in [auto, confirmed] {
        repo.detached_worktree(&bench.work().join(name));
    }
    scan(&app, &root).await;
    assert_eq!(app.worktrees(&project).await.unwrap().len(), 3);
    assert_eq!(
        listed(&app, &project).await,
        [(confirmed.clone(), LinkState::Confirmed, false)]
    );
    let registered = view(&app, &project, confirmed).await.registered.unwrap();
    assert_eq!(
        (
            registered.project_id,
            &registered.project[..],
            registered.worktree
        ),
        (project, "App", true)
    );
}

#[tokio::test]
async fn stopping_a_scan_while_matching_leaves_the_rest_as_it_was() {
    let bench = Bench::new();
    let repo = bench.repo("App");
    let head = repo.commit("一", &[("a.txt", "1\n")]);
    let name = |label: &str| format!("App-{label}-{}", short(&head));
    bench.folder(&name("一"), &["报告.md"]);
    let git = RecordingGit::new();
    let app = Arc::new(bench.open_with(git.clone()));
    let (root, project) = scan_allowing(&app, &bench.work(), "App").await;
    let finished = async || app.roots().await.unwrap()[0].scanned_ms;
    let before = finished().await;
    assert!(before.is_some());

    // 第二轮正在查询短号时停止。不等这次查询结束，也不把没有查完的当成不存在。
    bench.folder(&name("二"), &["报告.md"]);
    git.hold_next_lookup.store(true, Ordering::SeqCst);
    let slow = tokio::spawn({
        let (app, root) = (Arc::clone(&app), root.clone());
        async move { app.scan_root(&root, Arc::new(|_| {})).await }
    });
    git.held.notified().await;
    app.cancel_scan(&root);
    let stopped = tokio::time::timeout(Duration::from_secs(10), slow).await;
    let report = stopped.expect("停止之后很快返回").unwrap().unwrap();
    assert_eq!(report.completeness, Completeness::Cancelled);
    assert_eq!(finished().await, before, "没有做完，不更新完成时间");
    assert_eq!(
        listed(&app, &project.id).await,
        [(name("一"), CANDIDATE, false)]
    );

    let report = scan(&app, &root).await;
    assert_eq!(report.completeness, Completeness::Complete);
    assert_eq!(listed(&app, &project.id).await.len(), 2);
}
