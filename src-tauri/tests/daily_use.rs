//! 每天使用的几条路径：保存与恢复书签、移动目录、手工整理资料、查找、分页比较和自动刷新。

mod support;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use devdock_core::adapters::fs::Presence;
use devdock_core::adapters::git::{GitCli, GitReader};
use devdock_core::adapters::sqlite::{ProjectEdit, ReviewDecision};
use devdock_core::app::{
    BookmarkDraft, Change, HitKind, OpenTarget, Revision, Subscription, VersionCheck,
};
use devdock_core::domain::ids::{MaterialId, ProjectId, RootId, WorktreeId};
use devdock_core::domain::marker::Marker;
use devdock_core::domain::material::{LinkState, Resolution};
use devdock_core::{App, ErrorCode};
use support::*;

fn draft(
    project: &ProjectId,
    worktree: Option<&WorktreeId>,
    material: Option<(&MaterialId, &str)>,
    note: &str,
) -> BookmarkDraft {
    BookmarkDraft {
        id: None,
        project_id: project.clone(),
        worktree_id: worktree.cloned(),
        material_id: material.map(|(id, _)| id.clone()),
        file: material.map(|(_, file)| file.to_owned()),
        task_id: None,
        note: note.to_owned(),
    }
}

async fn confirm(app: &App, project: &ProjectId, name: &str) -> MaterialId {
    let link = material(app, project, name).await;
    let oid = link.oid.clone().unwrap();
    app.review_material(
        project,
        &link.material_id,
        seen(&link),
        ReviewDecision::Confirm { oid },
    )
    .await
    .unwrap();
    link.material_id
}

#[tokio::test]
async fn b1_resuming_lists_every_difference_and_changes_nothing() {
    let bench = Bench::new();
    let repo = bench.repo("客户/App");
    let first = repo.commit("一", &[("a.txt", "1\n")]);
    let name = format!("App-review-{}", short(&first));
    let folder = bench.folder(&format!("客户/{name}"), &["验收报告.md"]);

    let app = bench.open();
    let (_, project) = scan_allowing(&app, &bench.work(), "App").await;
    let tree = app.worktrees(&project.id).await.unwrap()[0].id.clone();
    let material_id = confirm(&app, &project.id, &name).await;
    let saved = app
        .save_bookmark(draft(
            &project.id,
            Some(&tree),
            Some((&material_id, "验收报告.md")),
            "  核对重启后的健康检查结果 ",
        ))
        .await
        .unwrap();
    assert_eq!(saved.note, "核对重启后的健康检查结果");
    assert_eq!(saved.head.as_ref(), Some(&first));

    // 重启后书签还在，没有任何差异。
    drop(app);
    let app = bench.open();
    assert_eq!(app.overview().await.unwrap().bookmarks.len(), 1);
    let plan = app.preview_resume(&saved.id).await.unwrap();
    assert_eq!(plan.directory.presence, Presence::Present);
    assert!(matches!(plan.version, VersionCheck::Same { .. }));
    let material = plan.material.unwrap();
    assert_eq!(material.saved_oid, material.current_oid);
    assert_eq!(material.file_present, Some(true));

    // HEAD 前进、资料改绑、报告被删。
    let second = repo.commit("二", &[("a.txt", "2\n"), ("b.txt", "1\n")]);
    let link = support::material(&app, &project.id, &name).await;
    app.review_material(
        &project.id,
        &material_id,
        seen(&link),
        ReviewDecision::Confirm {
            oid: second.clone(),
        },
    )
    .await
    .unwrap();
    std::fs::remove_file(folder.join("验收报告.md")).unwrap();
    let plan = app.preview_resume(&saved.id).await.unwrap();
    let VersionCheck::Changed {
        from,
        to,
        ahead,
        behind,
        files,
    } = plan.version
    else {
        panic!("{:?}", plan.version);
    };
    assert_eq!((&from.oid, &to.oid), (&first, &second));
    assert_eq!((ahead, behind, files), (1, 0, 2));
    let material = plan.material.unwrap();
    assert_eq!(material.saved_oid.as_ref(), Some(&first));
    assert_eq!(material.current_oid.as_ref(), Some(&second));
    assert_eq!(material.file_present, Some(false));

    // 目录被移走。
    std::fs::rename(bench.work().join("客户"), bench.outside("别处")).unwrap();
    let plan = app.preview_resume(&saved.id).await.unwrap();
    assert_eq!(plan.directory.presence, Presence::Missing);
    let VersionCheck::Unknown { oid, reason } = plan.version else {
        panic!("{:?}", plan.version);
    };
    assert_eq!((oid, reason.code), (first, ErrorCode::PathMissing));
    assert_eq!(plan.material.unwrap().presence, Presence::Missing);
    assert_eq!(
        Repo {
            dir: bench.outside("别处/App")
        }
        .head(),
        second,
        "恢复不会切换版本"
    );

    app.delete_bookmark(&saved.id).await.unwrap();
    assert!(app.overview().await.unwrap().bookmarks.is_empty());
}

#[tokio::test]
async fn b1_rewritten_and_lost_versions_are_told_apart() {
    let bench = Bench::new();
    let repo = bench.repo("App");
    repo.commit("一", &[("a.txt", "1\n")]);
    let saved_head = repo.commit("二", &[("a.txt", "2\n")]);
    let app = bench.open();
    let (_, project) = scan_allowing(&app, &bench.work(), "App").await;
    let saved = app
        .save_bookmark(draft(&project.id, None, None, "接着改"))
        .await
        .unwrap();

    repo.write("a.txt", "3\n");
    repo.git(&["commit", "--quiet", "--all", "--amend", "-m", "改写"]);
    let plan = app.preview_resume(&saved.id).await.unwrap();
    assert!(
        matches!(
            plan.version,
            VersionCheck::Changed {
                ahead: 1,
                behind: 1,
                files: 1,
                ..
            }
        ),
        "{:?}",
        plan.version
    );

    repo.git(&["reflog", "expire", "--expire=now", "--all"]);
    repo.git(&["gc", "--quiet", "--prune=now"]);
    let plan = app.preview_resume(&saved.id).await.unwrap();
    let VersionCheck::Lost { oid, current } = plan.version else {
        panic!("{:?}", plan.version);
    };
    assert_eq!(oid, saved_head);
    assert_eq!(current.unwrap().oid, repo.head());
}

#[tokio::test]
async fn plain_folders_can_be_bookmarked_without_a_version() {
    let bench = Bench::new();
    bench.folder("笔记", &["想法.md"]);
    let app = bench.open_with(no_git());
    let root = add_root(&app, &bench.work()).await;
    let notes = app.register_folder(&root, "笔记").await.unwrap();
    let saved = app
        .save_bookmark(draft(&notes.id, None, None, "整理第二节"))
        .await
        .unwrap();
    assert_eq!(saved.head, None);
    let plan = app.preview_resume(&saved.id).await.unwrap();
    assert!(matches!(plan.version, VersionCheck::NotRecorded));

    let view = app.project_view(&notes.id).await.unwrap();
    assert_eq!(view.entries[0].name, "想法.md");
    assert!(view.worktrees.is_empty() && view.issue.is_none());

    // 备注太长时拒绝，原有书签不变。
    let mut long = draft(&notes.id, None, None, &"长".repeat(501));
    long.id = Some(saved.id.clone());
    let error = app.save_bookmark(long).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidInput);
    assert_eq!(
        app.overview().await.unwrap().bookmarks[0].note,
        "整理第二节"
    );
}

#[tokio::test]
async fn moved_projects_keep_their_bookmarks_and_reviews() {
    let bench = Bench::new();
    let repo = bench.repo("客户/App");
    let head = repo.commit("一", &[("a.txt", "1\n")]);
    let name = format!("App-review-{}", short(&head));
    bench.folder(&format!("客户/{name}"), &["报告.md"]);
    let app = bench.open();
    let (root, project) = scan_allowing(&app, &bench.work(), "App").await;
    let tree = app.worktrees(&project.id).await.unwrap()[0].id.clone();
    let material_id = confirm(&app, &project.id, &name).await;
    let saved = app
        .save_bookmark(draft(
            &project.id,
            Some(&tree),
            Some((&material_id, "报告.md")),
            "",
        ))
        .await
        .unwrap();

    // 原目录还在时没有可迁移的。
    bench.folder("空目录", &[]);
    let error = app
        .preview_relocation(&project.id, &root, "空目录")
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidInput);

    std::fs::rename(bench.work().join("客户"), bench.work().join("归档")).unwrap();
    let report = scan(&app, &root).await;
    let missing: Vec<_> = report.missing.iter().map(|item| &item.project_id).collect();
    assert_eq!(missing, [&project.id, &project.id], "项目和资料都找不到了");
    assert_eq!(
        app.projects().await.unwrap().len(),
        2,
        "确认之前，新位置只是另一个项目"
    );

    let place = app
        .place(&bench.work().join("归档").join("App"))
        .await
        .unwrap();
    assert_eq!(place.rel, "归档/App");
    let preview = app
        .preview_relocation(&project.id, &place.root_id, &place.rel)
        .await
        .unwrap();
    let known = preview.commits.unwrap();
    assert_eq!((known.known, known.total), (1, 1));
    assert_eq!((preview.same_name, preview.materials), (true, 1));
    assert_eq!(preview.merges.as_deref(), Some("App"));

    app.relocate_project(&project.id, &place.root_id, &place.rel)
        .await
        .unwrap();
    let projects = app.projects().await.unwrap();
    assert_eq!(projects.len(), 1);
    assert_eq!(projects[0].id, project.id);
    let link = material(&app, &project.id, &name).await;
    assert_eq!(
        (link.material_id, link.state),
        (material_id, LinkState::Confirmed)
    );
    let plan = app.preview_resume(&saved.id).await.unwrap();
    assert!(plan.directory.saved.contains("客户"));
    assert!(plan.directory.current.contains("归档"));
    assert_eq!(plan.directory.presence, Presence::Present);
    assert!(matches!(plan.version, VersionCheck::Same { .. }));
    assert_eq!(plan.material.unwrap().file_present, Some(true));
    assert!(scan(&app, &root).await.missing.is_empty());
}

#[tokio::test]
async fn a_move_confirmed_from_an_outdated_check_changes_nothing() {
    let bench = Bench::new();
    bench.repo("App").commit("一", &[("a.txt", "1\n")]);
    let git = RecordingGit::new();
    let app = Arc::new(bench.open_with(git.clone()));
    let (root, project) = scan_allowing(&app, &bench.work(), "App").await;
    app.save_bookmark(draft(&project.id, None, None, "搬家之前"))
        .await
        .unwrap();
    std::fs::create_dir(bench.work().join("归档")).unwrap();
    std::fs::rename(bench.work().join("App"), bench.work().join("归档/App")).unwrap();

    // 核对的时候，新位置还没有登记。确认之前，扫描把它登记成了另一个项目。
    let before = app.preview_relocation(&project.id, &root, "归档/App");
    let before = before.await.unwrap();
    assert_eq!(before.merges, None);
    scan(&app, &root).await;
    let refused = app.confirm_relocation(&project.id, &root, "归档/App", before.seen);
    assert_eq!(refused.await.unwrap_err().code, ErrorCode::Stale);
    assert_eq!(app.projects().await.unwrap().len(), 2);
    assert_eq!(app.project(&project.id).await.unwrap().key, project.key);

    // 写入前的最后一刻，那个项目又不在了。这时也不能照旧写入。
    let now = app.preview_relocation(&project.id, &root, "归档/App");
    let now = now.await.unwrap();
    assert_eq!(now.merges.as_deref(), Some("App"));
    git.hold_next_identity.store(true, Ordering::SeqCst);
    let late = tokio::spawn({
        let (app, id, root, seen) = (app.clone(), project.id.clone(), root.clone(), now.seen);
        async move { app.confirm_relocation(&id, &root, "归档/App", seen).await }
    });
    let held = tokio::time::timeout(Duration::from_secs(20), git.held.notified());
    held.await.expect("应当停在读取之后");
    app.relocate_project(&project.id, &root, "归档/App")
        .await
        .unwrap();
    git.release.notify_one();
    let refused = late.await.unwrap().unwrap_err();
    assert_eq!(refused.code, ErrorCode::Stale);

    let projects = app.projects().await.unwrap();
    assert_eq!(projects.len(), 1);
    assert_eq!(
        (&projects[0].id, projects[0].key.name()),
        (&project.id, "App")
    );
    let bookmarks = app.overview().await.unwrap().bookmarks;
    assert_eq!(bookmarks.len(), 1);
}

#[tokio::test]
async fn a_different_repository_cannot_take_over_a_missing_project() {
    let bench = Bench::new();
    bench.repo("App").commit("一", &[("a.txt", "1\n")]);
    let app = bench.open();
    let (root, project) = scan_allowing(&app, &bench.work(), "App").await;
    std::fs::rename(bench.work().join("App"), bench.outside("App")).unwrap();
    bench.repo("新 App").commit("另一个", &[("b.txt", "2\n")]);
    bench.folder("不是仓库", &["a.txt"]);

    for (folder, code) in [
        ("新 App", ErrorCode::RepoChanged),
        ("不是仓库", ErrorCode::NotARepository),
        ("没有这个目录", ErrorCode::PathMissing),
        ("../App", ErrorCode::InvalidInput),
    ] {
        let error = app
            .relocate_project(&project.id, &root, folder)
            .await
            .unwrap_err();
        assert_eq!(error.code, code, "{folder}");
    }
    assert_eq!(app.project(&project.id).await.unwrap().key, project.key);
}

#[tokio::test]
async fn removing_a_workspace_keeps_what_another_one_still_covers() {
    let bench = Bench::new();
    let repo = bench.repo("组/App");
    let head = repo.commit("一", &[("a.txt", "1\n")]);
    let name = format!("App-review-{}", short(&head));
    bench.folder(&format!("组/{name}"), &["报告.md"]);
    bench.folder("别的项目", &["go.mod"]);

    let app = bench.open();
    let (outer, project) = scan_allowing(&app, &bench.work(), "App").await;
    confirm(&app, &project.id, &name).await;
    app.save_bookmark(draft(&project.id, None, None, "留着"))
        .await
        .unwrap();
    let usage = app.root_usage(&outer).await.unwrap();
    assert_eq!((usage.projects, usage.bookmarks, usage.reviews), (2, 1, 1));

    let inner = add_root(&app, &bench.work().join("组")).await;
    let usage = app.root_usage(&outer).await.unwrap();
    assert_eq!((usage.projects, usage.bookmarks, usage.reviews), (1, 0, 0));
    app.remove_root(&outer).await.unwrap();
    let overview = app.overview().await.unwrap();
    assert_eq!(overview.roots.len(), 1);
    assert_eq!(overview.projects.len(), 1);
    assert_eq!(overview.projects[0].root_id, inner);
    assert_eq!(overview.bookmarks.len(), 1);
    let link = material(&app, &project.id, &name).await;
    assert_eq!(link.state, LinkState::Confirmed);

    app.remove_root(&inner).await.unwrap();
    let overview = app.overview().await.unwrap();
    assert!(overview.roots.is_empty() && overview.projects.is_empty());
    assert!(overview.bookmarks.is_empty());
    assert!(bench.work().join("组/App/a.txt").is_file(), "磁盘文件不变");
}

#[tokio::test]
async fn folders_without_a_short_id_can_be_attached_by_hand() {
    let bench = Bench::new();
    let repo = bench.repo("App");
    let head = repo.commit("一", &[("a.txt", "1\n")]);
    bench.folder("设计稿", &["首页.md"]);
    bench.folder("截图", &["a.png"]);
    let app = bench.open();
    let (root, project) = scan_allowing(&app, &bench.work(), "App").await;
    assert!(app.materials(&project.id).await.unwrap().is_empty());

    app.attach_material(&project.id, &root, "设计稿", Some(head.clone()))
        .await
        .unwrap();
    let pending = app
        .attach_material(&project.id, &root, "截图", None)
        .await
        .unwrap();
    let error = app
        .attach_material(&project.id, &root, "App", None)
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidInput);

    // 扫描不会收回手工添加的资料。
    scan(&app, &root).await;
    let design = material(&app, &project.id, "设计稿").await;
    assert_eq!(
        (design.state, design.oid.as_ref()),
        (LinkState::Confirmed, Some(&head))
    );
    let shots = material(&app, &project.id, "截图").await;
    assert_eq!((shots.state, &shots.oid), (LinkState::Candidate, &None));
    let detail = app.material_detail(&project.id, &pending).await.unwrap();
    assert!(detail.hints.is_empty() && detail.resolution.is_none());
    assert_eq!(detail.entries[0].name, "a.png");
}

#[tokio::test]
async fn details_explain_why_a_folder_matched() {
    let bench = Bench::new();
    let repo = bench.repo("App");
    let head = repo.commit("修正健康检查", &[("a.txt", "1\n")]);
    let name = format!("App-review6-{}", short(&head));
    let lost = format!("App-review-{}", absent_prefix(&repo));
    bench.folder(&name, &["第六轮验收报告.md"]);
    bench.folder(&lost, &["报告.md"]);
    let app = bench.open();
    let (_, project) = scan_allowing(&app, &bench.work(), "App").await;

    let id = material(&app, &project.id, &name).await.material_id;
    let detail = app.material_detail(&project.id, &id).await.unwrap();
    assert_eq!(detail.hints, [short(&head)]);
    assert!(matches!(detail.resolution, Some(Resolution::Commit { .. })));
    assert_eq!(detail.commits[0].subject, "修正健康检查");
    assert_eq!(detail.material.round, Some(6));
    assert_eq!(detail.material.title.as_deref(), Some("第六轮验收报告"));

    let id = material(&app, &project.id, &lost).await.material_id;
    let detail = app.material_detail(&project.id, &id).await.unwrap();
    assert!(matches!(detail.resolution, Some(Resolution::Missing)));
    assert!(detail.commits.is_empty() && detail.issue.is_none());
}

#[tokio::test]
async fn a_short_id_finds_both_reports() {
    let bench = Bench::new();
    let repo = bench.repo("HarborAPI");
    let head = repo.commit("一", &[("a.txt", "1\n")]);
    for (label, report) in [
        ("review", "第五轮验收报告.md"),
        ("review6", "第六轮验收报告.md"),
    ] {
        bench.folder(&format!("HarborAPI-{label}-{}", short(&head)), &[report]);
    }
    let app = bench.open();
    let (_, project) = scan_allowing(&app, &bench.work(), "HarborAPI").await;

    let results = app.search(&short(&head).to_uppercase()).await.unwrap();
    assert!(!results.incomplete);
    let materials: Vec<_> = results
        .hits
        .iter()
        .filter(|hit| hit.kind == HitKind::Material)
        .collect();
    assert_eq!(materials.len(), 2);
    assert!(materials.iter().all(|hit| hit.exact));
    assert_eq!(results.hits[0].kind, HitKind::Worktree, "当前版本排在前面");

    let results = app.search("第六轮").await.unwrap();
    assert_eq!(results.hits.len(), 1);
    assert_eq!(results.hits[0].kind, HitKind::File);
    let results = app.search("harborapi").await.unwrap();
    assert_eq!(results.hits[0].kind, HitKind::Project);
    assert!(results.hits[0].exact);
    let results = app.search("main").await.unwrap();
    assert_eq!(results.hits[0].kind, HitKind::Worktree);
    assert!(app.search("  ").await.unwrap().hits.is_empty());

    // 移除后搜不到，手工登记后恢复。
    let hide = ProjectEdit {
        hidden: Some(true),
        ..ProjectEdit::default()
    };
    app.edit_project(&project.id, hide).await.unwrap();
    assert!(app.search("harborapi").await.unwrap().hits.is_empty());

    // 刚启动、还没建立文件索引时要说明。
    drop(app);
    let app = bench.open();
    assert!(app.search("第六轮").await.unwrap().incomplete);
}

#[tokio::test]
async fn previews_stay_inside_registered_folders() {
    let bench = Bench::new();
    let repo = bench.repo("App");
    let head = repo.commit("一", &[("a.txt", "1\n")]);
    let name = format!("App-review-{}", short(&head));
    let folder = bench.folder(&name, &["报告.md"]);
    std::fs::write(bench.outside("私人.txt"), "不能看到\n").unwrap();
    std::fs::write(folder.join("图片.png"), [0u8, 159, 146, 150]).unwrap();
    std::fs::write(folder.join("长.txt"), "行\n".repeat(200_000)).unwrap();
    let app = bench.open();
    let (_, project) = scan_allowing(&app, &bench.work(), "App").await;
    let id = material(&app, &project.id, &name).await.material_id;
    let preview = async |file: &str| {
        app.preview_file(&OpenTarget::Material {
            project_id: project.id.clone(),
            material_id: id.clone(),
            file: Some(file.to_owned()),
        })
        .await
    };

    let text = preview("报告.md").await.unwrap();
    assert!(text.text.starts_with("合成资料") && !text.truncated);
    let long = preview("长.txt").await.unwrap();
    assert!(long.truncated && long.text.len() <= 256 * 1024);
    for file in ["../../私人.txt", "/etc/hostname", "", ".."] {
        let error = preview(file).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidInput, "{file}");
    }
    assert_eq!(
        preview("图片.png").await.unwrap_err().code,
        ErrorCode::InvalidInput
    );
    assert_eq!(
        preview("没有.md").await.unwrap_err().code,
        ErrorCode::PathMissing
    );
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(bench.outside("私人.txt"), folder.join("链接.txt")).unwrap();
        let error = preview("链接.txt").await.unwrap_err();
        assert_eq!(error.code, ErrorCode::OutOfScope);
    }

    // 别的项目不能借用这份资料的编号。
    let other = bench.folder("Other", &["go.mod"]);
    app.scan_root(&project.root_id, Arc::new(|_| {}))
        .await
        .unwrap();
    let stranger = project_at(&app, "Other").await;
    let target = OpenTarget::Material {
        project_id: stranger.id.clone(),
        material_id: id.clone(),
        file: None,
    };
    let error = app.resolve_target(&target).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound);
    let target = OpenTarget::Project {
        project_id: stranger.id.clone(),
        file: None,
    };
    let path = app.resolve_target(&target).await.unwrap();
    assert!(path.ends_with("Other"));
    std::fs::remove_dir_all(other).unwrap();
    let error = app.resolve_target(&target).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::PathMissing);
}

#[tokio::test]
async fn long_comparisons_are_paged_against_fixed_commits() {
    let bench = Bench::new();
    let repo = bench.repo("App");
    let first = repo.commit("一", &[("a.txt", "1\n")]);
    for number in 0..450 {
        repo.write(&format!("gen/{number:03}.txt"), "行\n");
    }
    let second = repo.commit("二", &[]);
    let app = bench.open();
    let (_, project) = scan_allowing(&app, &bench.work(), "App").await;
    let tree = app.worktrees(&project.id).await.unwrap()[0].id.clone();

    let from = Revision::Commit { oid: first.clone() };
    let head = Revision::Worktree { worktree_id: tree };
    let page = app
        .compare_revisions(&project.id, &from, &head, 0)
        .await
        .unwrap();
    assert_eq!((page.totals.files, page.totals.added), (450, 450));
    assert_eq!((page.files.len(), page.next), (200, Some(200)));
    assert_eq!((page.ahead, page.behind), (1, 0));

    // 翻页期间又有新提交，后面几页仍然属于同一次比较。
    repo.commit("三", &[("a.txt", "2\n")]);
    let fixed = Revision::Commit { oid: page.to.oid };
    let mut paths: Vec<_> = page.files.into_iter().map(|file| file.path).collect();
    let mut next = page.next;
    while let Some(offset) = next {
        let page = app
            .compare_revisions(&project.id, &from, &fixed, offset)
            .await
            .unwrap();
        assert_eq!(page.to.oid, second);
        paths.extend(page.files.into_iter().map(|file| file.path));
        next = page.next;
    }
    paths.sort_unstable();
    paths.dedup();
    assert_eq!(paths.len(), 450);

    let matches = app
        .resolve_revision(&project.id, short(&first))
        .await
        .unwrap();
    assert_eq!(matches.commits.len(), 1);
    let error = app.resolve_revision(&project.id, "主线").await.unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidInput);
    let history = app.history(&project.id, None, 2).await.unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(history[1].oid, second);
}

#[tokio::test]
async fn preferences_survive_a_restart() {
    let bench = Bench::new();
    let app = bench.open();
    assert_eq!(app.editor().await.unwrap(), None);
    let editor = bench.outside("编辑器.exe");
    let error = app.set_editor(Some(&editor)).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::ProgramMissing);
    std::fs::write(&editor, "").unwrap();
    app.set_editor(Some(&editor)).await.unwrap();

    // 不能运行的 Git 不会替换原来的设置。
    let broken = app.use_git(Some(&editor), no_git()).await.unwrap_err();
    assert_eq!(broken.code, ErrorCode::GitMissing);
    assert!(!app.tools().await.unwrap().git.custom);
    let git = GitCli::detect();
    let program = git.program().unwrap().to_path_buf();
    app.use_git(Some(&program), Arc::new(git)).await.unwrap();
    drop(app);

    let app = bench.open();
    let tools = app.tools().await.unwrap();
    assert!(tools.git.custom && tools.git.version.is_some());
    assert_eq!(tools.editor.as_deref(), editor.to_str());
    app.set_editor(None).await.unwrap();
    assert_eq!(app.editor().await.unwrap(), None);
}

/// 等到某种变化。文件系统事件的到达时间不固定，因此给足时间。
async fn until(updates: &mut Subscription, wanted: impl Fn(&Change) -> bool) {
    let search = async {
        while let Some(update) = updates.next().await {
            if wanted(&update.change) {
                return;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(20), search)
        .await
        .expect("没有等到变化通知");
}

/// 等后台首轮扫描结束、不再有新的变化。
async fn settle(updates: &mut Subscription) {
    while tokio::time::timeout(Duration::from_millis(1_500), updates.next())
        .await
        .is_ok()
    {}
}

/// 这个工作区的一轮扫描结束。
fn scanned(root: &RootId) -> impl Fn(&Change) -> bool {
    move |change| matches!(change, Change::Scan { root_id, running: false } if root_id == root)
}

#[tokio::test]
async fn changes_on_disk_show_up_without_a_manual_refresh() {
    let bench = Bench::new();
    let repo = bench.repo("App");
    repo.commit("一", &[("a.txt", "1\n")]);
    let linked = repo.detached_worktree(&bench.work().join("App-核对"));
    let app = Arc::new(bench.open());
    let (root, project) = scan_allowing(&app, &bench.work(), "App").await;
    let trees = app.worktrees(&project.id).await.unwrap();
    let mut updates = app.subscribe();
    let follower = tokio::spawn(Arc::clone(&app).follow_changes());
    until(&mut updates, scanned(&root)).await;
    settle(&mut updates).await;

    let edited = |tree: &WorktreeId| {
        let (project_id, worktree_id) = (project.id.clone(), tree.clone());
        move |change: &Change| {
            change
                == &Change::Worktree {
                    project_id: project_id.clone(),
                    worktree_id: worktree_id.clone(),
                }
        }
    };
    app.watch_project(&project.id, Some(&trees[0].id))
        .await
        .unwrap();
    repo.write("a.txt", "2\n");
    until(&mut updates, edited(&trees[0].id)).await;

    // 查询状态本身不能再引起刷新。
    settle(&mut updates).await;
    app.local_changes(&project.id, &trees[0].id).await.unwrap();
    let quiet = tokio::time::timeout(Duration::from_secs(1), updates.next()).await;
    assert!(quiet.is_err(), "只读查询触发了刷新：{quiet:?}");

    let head = repo.commit("二", &[]);
    until(&mut updates, |change| {
        change
            == &Change::Project {
                project_id: project.id.clone(),
            }
    })
    .await;
    let stored = app.worktrees(&project.id).await.unwrap()[0].head.clone();
    assert_eq!(stored, Some(head));

    // 换到链接工作树后，只看它的文件，但仍然知道主仓库的分支变化。
    settle(&mut updates).await;
    app.watch_project(&project.id, Some(&trees[1].id))
        .await
        .unwrap();
    linked.write("b.txt", "1\n");
    until(&mut updates, edited(&trees[1].id)).await;
    linked.commit("三", &[]);
    until(&mut updates, |change| {
        matches!(change, Change::Project { .. })
    })
    .await;

    // 工作区里多出一个项目。
    settle(&mut updates).await;
    bench.folder("新项目", &["go.mod"]);
    until(&mut updates, |change| change == &Change::Catalog).await;
    assert!(known(&app, &root).await.contains(&"新项目".to_owned()));

    // 在这个普通目录里建立仓库。
    let plain = project_at(&app, "新项目").await;
    settle(&mut updates).await;
    app.watch_project(&plain.id, None).await.unwrap();
    bench.repo("新项目");
    until(&mut updates, scanned(&root)).await;
    let markers = app.project(&plain.id).await.unwrap().markers;
    assert!(markers.contains(&Marker::Git), "{markers:?}");

    app.unwatch_project();
    follower.abort();
}

/// 正在显示的目录被删掉或移走，随后在原处重新建立。
async fn put_back_in_place(git: bool, moved: bool) {
    let bench = Bench::new();
    let dir = bench.folder("App", &["go.mod"]);
    let app = Arc::new(bench.open());
    let (root, project) = if git {
        Repo::init(dir.clone()).commit("一", &[]);
        scan_allowing(&app, &bench.work(), "App").await
    } else {
        let root = add_root(&app, &bench.work()).await;
        scan(&app, &root).await;
        (root, project_at(&app, "App").await)
    };
    let trees = app.worktrees(&project.id).await.unwrap();
    let tree = trees.first().map(|tree| tree.id.clone());
    let mut updates = app.subscribe();
    let follower = tokio::spawn(Arc::clone(&app).follow_changes());
    until(&mut updates, scanned(&root)).await;
    settle(&mut updates).await;
    app.watch_project(&project.id, tree.as_ref()).await.unwrap();

    if moved {
        std::fs::rename(&dir, bench.work().join("App-旧")).unwrap();
    } else {
        std::fs::remove_dir_all(&dir).unwrap();
    }
    bench.folder("App", &["package.json"]);
    let head = git.then(|| Repo::init(dir.clone()).commit("重新开始", &[]));
    // 通知只说明有变化，一直等到读出新仓库的提交。
    if let Some(head) = head {
        while app.worktrees(&project.id).await.unwrap()[0].head.as_ref() != Some(&head) {
            until(&mut updates, |change| {
                matches!(change, Change::Project { .. })
            })
            .await;
        }
    }
    settle(&mut updates).await;

    write(&dir, "b.txt", "改动\n");
    until(&mut updates, |change| {
        matches!(change, Change::Project { .. } | Change::Worktree { .. })
    })
    .await;
    follower.abort();
}

#[tokio::test]
async fn a_folder_put_back_in_place_is_still_followed() {
    tokio::join!(
        put_back_in_place(true, false),
        put_back_in_place(true, true),
        put_back_in_place(false, false),
        put_back_in_place(false, true),
    );
}

#[tokio::test]
async fn a_folder_moved_right_after_startup_is_still_noticed() {
    let bench = Bench::new();
    bench.folder("App", &["go.mod"]);
    let app = Arc::new(bench.open());
    let root = add_root(&app, &bench.work()).await;
    let mut updates = app.subscribe();
    let follower = tokio::spawn(Arc::clone(&app).follow_changes());
    until(&mut updates, scanned(&root)).await;
    // 紧接着第一轮扫描移走目录，此时还没有等到任何一次安静期。
    std::fs::rename(bench.work().join("App"), bench.work().join("App2")).unwrap();
    until(&mut updates, scanned(&root)).await;
    let overview = app.overview().await.unwrap();
    let app_card = |name: &str| overview.projects.iter().find(|card| card.folder == name);
    assert!(app_card("App").unwrap().missing);
    assert!(!app_card("App2").unwrap().missing);
    follower.abort();
}

async fn known(app: &App, root: &RootId) -> Vec<String> {
    let projects = app.projects().await.unwrap();
    projects
        .into_iter()
        .filter(|project| &project.root_id == root)
        .map(|project| project.key.name().to_owned())
        .collect()
}
