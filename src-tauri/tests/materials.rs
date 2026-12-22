//! 重扫时怎样处理已有的资料：用户整理过的一直保留，自动建议跟着磁盘上的实际情况走。

mod support;

use devdock_core::App;
use devdock_core::adapters::sqlite::ReviewDecision;
use devdock_core::domain::ids::{MaterialId, ProjectId, RootId};
use devdock_core::domain::material::LinkState;
use devdock_core::domain::oid::Oid;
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
