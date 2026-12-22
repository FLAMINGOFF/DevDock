//! 开发指南规定的第一条集成测试。
//!
//! 它守住三类最容易出错的地方：把两份资料合成一份、重扫覆盖用户的选择、把同一提交的两个
//! 工作树混为一谈。

mod support;

use devdock_core::adapters::git::ChangeKind;
use devdock_core::adapters::sqlite::{LinkSeen, ReviewDecision};
use devdock_core::domain::material::LinkState;
use support::{Bench, absent_prefix, material, scan, scan_allowing, short};

#[tokio::test]
async fn choices_stay_independent_across_rescans_restarts_and_worktrees() {
    let bench = Bench::new();
    let repo = bench.repo("HarborAPI");
    let first = repo.commit(
        "初始版本",
        &[("README.md", "一\n"), ("main.go", "package main\n")],
    );
    let head = repo.commit("修正健康检查", &[("README.md", "一\n二\n")]);
    assert_ne!(first, head);

    let fifth = format!("HarborAPI-review-{}", short(&head));
    let sixth = format!("HarborAPI-review6-{}", short(&head));
    let lost = format!("HarborAPI-review-{}", absent_prefix(&repo));
    bench.folder(&fifth, &["第五轮验收报告.md"]);
    bench.folder(&sixth, &["第六轮验收报告.md"]);
    bench.folder(&lost, &["验收报告.md"]);

    let app = bench.open();
    let (root, project) = scan_allowing(&app, &bench.work(), "HarborAPI").await;

    // 一个工作树、两条独立可解析候选、一条未解析候选。
    let worktrees = app.worktrees(&project.id).await.unwrap();
    assert_eq!(worktrees.len(), 1);
    assert_eq!(worktrees[0].branch.as_deref(), Some("main"));
    assert_eq!(worktrees[0].head.as_ref(), Some(&head));

    let links = app.materials(&project.id).await.unwrap();
    assert_eq!(links.len(), 3);
    assert!(links.iter().all(|link| link.state == LinkState::Candidate));
    let (fifth_link, sixth_link) = (
        material(&app, &project.id, &fifth).await,
        material(&app, &project.id, &sixth).await,
    );
    assert_ne!(fifth_link.material_id, sixth_link.material_id);
    assert_eq!(fifth_link.oid.as_ref(), Some(&head), "入库的是完整编号");
    assert_eq!(sixth_link.oid.as_ref(), Some(&head));
    let lost_link = material(&app, &project.id, &lost).await;
    assert_eq!(lost_link.oid, None);
    assert!(lost.ends_with(&lost_link.hint), "保留原短号");

    // 确认第六轮，忽略第五轮。
    let seen = |link: &devdock_core::domain::catalog::MaterialLink| LinkSeen {
        state: link.state,
        oid: link.oid.clone(),
    };
    app.review_material(
        &project.id,
        &sixth_link.material_id,
        seen(&sixth_link),
        ReviewDecision::Confirm { oid: head.clone() },
    )
    .await
    .unwrap();
    app.review_material(
        &project.id,
        &fifth_link.material_id,
        seen(&fifth_link),
        ReviewDecision::Ignore,
    )
    .await
    .unwrap();

    // 重扫，再关闭并重新打开数据库。
    scan(&app, &root).await;
    drop(app);
    let app = bench.open();
    scan(&app, &root).await;
    let states = async |name: &str| material(&app, &project.id, name).await.state;
    assert_eq!(states(&sixth).await, LinkState::Confirmed);
    assert_eq!(states(&fifth).await, LinkState::Ignored);
    assert_eq!(states(&lost).await, LinkState::Candidate);
    assert!(
        bench
            .work()
            .join(&fifth)
            .join("第五轮验收报告.md")
            .is_file()
    );

    // 增加同 HEAD 的分离工作树，只改其中一个文件。
    let detached = repo.detached_worktree(&bench.work().join("HarborAPI-核对"));
    detached.write("README.md", "一\n二\n三\n");
    let report = scan(&app, &root).await;
    assert_eq!(report.projects.len(), 1, "链接工作树不应变成另一个项目");

    let worktrees = app.worktrees(&project.id).await.unwrap();
    let [main, other] = worktrees.as_slice() else {
        panic!("{worktrees:?}");
    };
    assert_eq!(main.key, project.key, "主工作树排在前面");
    assert_eq!(
        (other.branch.as_deref(), other.head.as_ref()),
        (None, Some(&head))
    );

    let (a, b) = (main.head.as_ref().unwrap(), other.head.as_ref().unwrap());
    assert!(
        app.compare_commits(&project.id, a, b)
            .await
            .unwrap()
            .is_empty()
    );

    let clean = app.local_changes(&project.id, &main.id).await.unwrap();
    assert_eq!(clean.summary.files, 0);
    let dirty = app.local_changes(&project.id, &other.id).await.unwrap();
    assert_eq!((dirty.summary.files, dirty.summary.unstaged), (1, 1));
    assert_eq!(dirty.files[0].path, "README.md");
    let change = dirty.files[0].unstaged.unwrap();
    assert_eq!(change.kind, ChangeKind::Modified);
    assert_eq!(
        change.lines.map(|lines| (lines.added, lines.deleted)),
        Some((1, 0))
    );
}
