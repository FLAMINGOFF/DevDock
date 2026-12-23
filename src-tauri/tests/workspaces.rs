//! 几个工作区互相嵌套，或者共用同一个仓库：扫描结果各自完整，移除其中一个只带走预览里写明的内容。

mod support;

use std::path::Path;
use std::sync::Arc;

use devdock_core::adapters::fs::Presence;
use devdock_core::adapters::sqlite::{ProjectEdit, ReviewDecision};
use devdock_core::app::{
    BookmarkDraft, Completeness, HitKind, LinkedFolder, MissingKind, RootUsage, ScanEvent,
    ScanReport, TaskDraft, TaskSeen, VersionCheck,
};
use devdock_core::domain::ids::{MaterialId, ProjectId, RootId, WorktreeId};
use devdock_core::domain::material::LinkState;
use devdock_core::domain::task::{Program, TaskKind, TaskSpec};
use devdock_core::{App, ErrorCode};
use support::*;

/// 直接从数据文件里数出来的记录数量，用来核对预览。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stored {
    projects: usize,
    bookmarks: usize,
    /// 带着资料的书签。
    located: usize,
    tasks: usize,
    reviews: usize,
}

impl Stored {
    fn read(bench: &Bench) -> Self {
        let connection = rusqlite::Connection::open(bench.database()).unwrap();
        let count = |rows: &str| {
            let sql = format!("SELECT count(*) FROM {rows}");
            let found = connection.query_row(&sql, [], |row| row.get::<_, i64>(0));
            found.unwrap() as usize
        };
        Self {
            projects: count("projects"),
            bookmarks: count("bookmarks"),
            located: count("bookmarks WHERE material_id IS NOT NULL"),
            tasks: count("tasks"),
            reviews: count("material_links WHERE state <> 'candidate' OR manual = 1"),
        }
    }
}

/// 移除一个工作区，并确认实际少掉的和预览一致。`located` 是随项目一起删除的书签里带着资料的。
async fn remove(bench: &Bench, app: &App, root: &RootId, located: usize) -> RootUsage {
    let usage = app.root_usage(root).await.unwrap();
    let before = Stored::read(bench);
    app.remove_root(root).await.unwrap();
    let after = Stored::read(bench);
    assert_eq!(
        after,
        Stored {
            projects: before.projects - usage.projects,
            bookmarks: before.bookmarks - usage.bookmarks,
            located: before.located - usage.detached_bookmarks - located,
            tasks: before.tasks - usage.tasks,
            reviews: before.reviews - usage.reviews,
        },
        "预览是 {usage:?}，移除之前是 {before:?}"
    );
    usage
}

async fn bookmark(app: &App, project: &ProjectId, material: Option<&MaterialId>) {
    let draft = BookmarkDraft {
        id: None,
        project_id: project.clone(),
        worktree_id: None,
        material_id: material.cloned(),
        file: material.map(|_| "报告.md".into()),
        task_id: None,
        note: "留着".into(),
    };
    app.save_bookmark(draft).await.unwrap();
}

async fn task(app: &App, project: &ProjectId) {
    let program = Program::Tool { name: "go".into() };
    let draft = TaskDraft {
        seen: None,
        project_id: project.clone(),
        worktree_id: None,
        name: "测试".into(),
        spec: TaskSpec::new(TaskKind::Once, program, vec!["test".into()]),
    };
    app.save_task(draft).await.unwrap();
}

/// 每个项目在报告里的位置和归到它名下的其他目录。
fn listed(report: &ScanReport) -> Vec<(&str, Vec<&str>)> {
    let projects = report.projects.iter();
    let mut listed: Vec<_> = projects
        .map(|item| {
            let linked = item.linked.iter().map(|rel| &rel[..]).collect();
            (&item.rel[..], linked)
        })
        .collect();
    listed.sort_unstable();
    listed
}

fn missing(report: &ScanReport) -> Vec<(MissingKind, bool)> {
    let items = report.missing.iter();
    items
        .map(|item| (item.kind, Path::new(&item.display_path).is_dir()))
        .collect()
}

#[tokio::test]
async fn removal_deletes_exactly_what_the_preview_lists() {
    let bench = Bench::new();
    let repo = bench.repo("组/App");
    let head = repo.commit("一", &[("a.txt", "1\n")]);
    bench.folder("别的项目", &["go.mod"]);
    // 和 App 在同一个上级目录，由扫描给出建议。
    let suggested = format!("App-review-{}", short(&head));
    bench.folder(&format!("组/{suggested}"), &["报告.md"]);
    // 另一个工作区里的资料，只属于上面的项目。
    let shelf = bench.outside("书架");
    for name in ["确认的", "待定的", "忽略的"] {
        write(&shelf.join(name), "报告.md", "合成资料\n");
    }

    let app = bench.open();
    let (outer, project) = scan_allowing(&app, &bench.work(), "App").await;
    let inner = add_root(&app, &bench.work().join("组")).await;
    let shelf = add_root(&app, &shelf).await;
    let attach = async |name: &str, oid| {
        let added = app.attach_material(&project.id, &shelf, name, oid).await;
        added.unwrap()
    };
    let confirmed = attach("确认的", Some(head.clone())).await;
    let pending = attach("待定的", None).await;
    let ignored = attach("忽略的", None).await;
    let link = material(&app, &project.id, "忽略的").await;
    app.review_material(&project.id, &ignored, seen(&link), ReviewDecision::Ignore)
        .await
        .unwrap();
    let near = material(&app, &project.id, &suggested).await.material_id;

    let other = project_at(&app, "别的项目").await.id;
    for material in [Some(&confirmed), Some(&pending), Some(&near), None] {
        bookmark(&app, &project.id, material).await;
    }
    bookmark(&app, &other, None).await;
    task(&app, &project.id).await;
    task(&app, &other).await;

    // 项目留在别的工作区，但它的三条手工整理过的关联和两个书签的定位会丢失。
    let usage = remove(&bench, &app, &shelf, 0).await;
    let expected = RootUsage {
        projects: 0,
        bookmarks: 0,
        tasks: 0,
        reviews: 3,
        detached_bookmarks: 2,
    };
    assert_eq!(usage, expected);
    let bookmarks = app.overview().await.unwrap().bookmarks;
    let located = bookmarks.iter().filter(|item| item.file.is_some()).count();
    assert_eq!((bookmarks.len(), located), (5, 1), "书签都还在");

    // 里层的工作区仍然包含 App 和它旁边的资料，外层只带走自己的那一个。
    let usage = remove(&bench, &app, &outer, 0).await;
    assert_eq!((usage.projects, usage.bookmarks, usage.tasks), (1, 1, 1));
    assert_eq!((usage.reviews, usage.detached_bookmarks), (0, 0));
    let link = material(&app, &project.id, &suggested).await;
    assert_eq!(
        (link.root_id, link.state),
        (inner.clone(), LinkState::Candidate)
    );

    // 从没有处理过的建议随时可以重新得到，不计入预览。
    let usage = remove(&bench, &app, &inner, 1).await;
    assert_eq!((usage.projects, usage.bookmarks, usage.tasks), (1, 4, 1));
    assert_eq!((usage.reviews, usage.detached_bookmarks), (0, 0));
}

/// 预览之后做一件事，再按那份预览确认。清单已经不同，应当什么也不删。
async fn outdated(bench: &Bench, app: &App, root: &RootId, what: &str, change: impl Future) {
    let preview = app.preview_removal(root).await.unwrap();
    change.await;
    let before = Stored::read(bench);
    let error = app.confirm_removal(root, preview.seen).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::Stale, "{what}");
    assert_eq!(Stored::read(bench), before, "{what}");
}

#[tokio::test]
async fn a_removal_confirmed_from_an_outdated_preview_deletes_nothing() {
    let bench = Bench::new();
    let head = bench.repo("App").commit("一", &[("a.txt", "1\n")]);
    let shelf = bench.outside("书架");
    for name in ["一起移除的", "后来添加的"] {
        write(&shelf.join(name), "报告.md", "合成资料\n");
    }
    let app = bench.open();
    let (work, project) = scan_allowing(&app, &bench.work(), "App").await;
    let project = &project.id;
    let shelf_root = add_root(&app, &shelf).await;
    let added = app.attach_material(project, &shelf_root, "一起移除的", Some(head));
    let added = added.await.unwrap();
    task(&app, project).await;

    // 其他工作区的书签用到这里的资料。
    outdated(&bench, &app, &shelf_root, "新书签", async {
        bookmark(&app, project, Some(&added)).await
    })
    .await;
    let saved = app.overview().await.unwrap().bookmarks.remove(0);
    outdated(&bench, &app, &shelf_root, "只改备注", async {
        let draft = BookmarkDraft {
            id: Some(saved.id.clone()),
            project_id: project.clone(),
            worktree_id: None,
            material_id: Some(added.clone()),
            file: Some("报告.md".into()),
            task_id: None,
            note: "换一句".into(),
        };
        app.save_bookmark(draft).await.unwrap()
    })
    .await;
    outdated(&bench, &app, &shelf_root, "新资料", async {
        let added = app.attach_material(project, &shelf_root, "后来添加的", None);
        added.await.unwrap()
    })
    .await;
    outdated(&bench, &app, &shelf_root, "改为忽略", async {
        let link = material(&app, project, "一起移除的").await;
        app.review_material(project, &added, seen(&link), ReviewDecision::Ignore)
            .await
            .unwrap()
    })
    .await;
    outdated(
        &bench,
        &app,
        &shelf_root,
        "另一个工作区也包含它",
        async { add_root(&app, &shelf.join("一起移除的")).await },
    )
    .await;

    // 项目自己的记录。
    outdated(&bench, &app, &work, "删除书签", async {
        app.delete_bookmark(&saved.id).await.unwrap()
    })
    .await;
    outdated(&bench, &app, &work, "修改任务", async {
        let board = app.task_board(project).await.unwrap();
        let current = &board.tasks[0];
        let program = Program::Tool { name: "go".into() };
        let draft = TaskDraft {
            seen: Some(TaskSeen {
                id: current.id.clone(),
                revision: current.revision,
            }),
            project_id: project.clone(),
            worktree_id: None,
            name: "换个名称".into(),
            spec: TaskSpec::new(TaskKind::Once, program, vec!["vet".into()]),
        };
        app.save_task(draft).await.unwrap()
    })
    .await;
    let edit = ProjectEdit {
        name: Some("港口".into()),
        ..ProjectEdit::default()
    };
    outdated(&bench, &app, &work, "改了显示名", async {
        app.edit_project(project, edit).await.unwrap()
    })
    .await;
    outdated(&bench, &app, &work, "收回许可", async {
        app.set_git_access(project, false).await.unwrap()
    })
    .await;
    outdated(&bench, &app, &work, "新项目", async {
        bench.folder("新来的", &["go.mod"]);
        scan(&app, &work).await
    })
    .await;

    // 核对过现在的清单之后，移除的正是它。
    remove(&bench, &app, &shelf_root, 0).await;
    remove(&bench, &app, &work, 0).await;
    let error = app.preview_removal(&work).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound);
}

#[tokio::test]
async fn changes_outside_the_list_do_not_interrupt_a_removal() {
    let bench = Bench::new();
    let repo = bench.repo("App");
    let head = repo.commit("一", &[("a.txt", "1\n")]);
    let shelf = bench.outside("书架");
    write(&shelf.join("资料"), "报告.md", "合成资料\n");
    bench.folder("别的项目", &["go.mod"]);
    let app = bench.open();
    let (work, project) = scan_allowing(&app, &bench.work(), "App").await;
    let shelf = add_root(&app, &shelf).await;
    let project = &project.id;
    let added = app.attach_material(project, &shelf, "资料", Some(head.clone()));
    let added = added.await.unwrap();
    bookmark(&app, project, Some(&added)).await;

    let preview = app.preview_removal(&shelf).await.unwrap();
    // 别的书签和任务，没有处理过的建议，重新扫描，以及只影响排列的变化。
    bookmark(&app, project, None).await;
    task(&app, project).await;
    bench.folder(&format!("App-review-{}", short(&head)), &["报告.md"]);
    scan(&app, &work).await;
    scan(&app, &shelf).await;
    app.open_project(&project_at(&app, "别的项目").await.id)
        .await
        .unwrap();
    app.open_project(project).await.unwrap();
    assert_eq!(app.preview_removal(&shelf).await.unwrap(), preview);
    app.confirm_removal(&shelf, preview.seen).await.unwrap();
    assert_eq!(app.roots().await.unwrap().len(), 1);
}

#[tokio::test]
async fn materials_that_another_workspace_still_covers_are_kept() {
    let bench = Bench::new();
    let head = bench.repo("App").commit("一", &[("a.txt", "1\n")]);
    bench.folder("书架/资料", &["报告.md"]);
    let app = bench.open();
    let (outer, project) = scan_allowing(&app, &bench.work(), "App").await;
    let shelf = add_root(&app, &bench.work().join("书架")).await;
    let added = app.attach_material(&project.id, &shelf, "资料", Some(head));
    let added = added.await.unwrap();
    bookmark(&app, &project.id, Some(&added)).await;

    let usage = remove(&bench, &app, &shelf, 0).await;
    assert_eq!((usage.reviews, usage.detached_bookmarks), (0, 0));
    let link = material(&app, &project.id, "资料").await;
    assert_eq!((link.root_id, link.state), (outer, LinkState::Confirmed));

    // 反过来，项目不在了，留在里层工作区的资料也不再有关联。
    let shelf = add_root(&app, &bench.work().join("书架")).await;
    let usage = remove(&bench, &app, &link_root(&app, &project.id).await, 1).await;
    assert_eq!((usage.projects, usage.bookmarks, usage.reviews), (1, 1, 1));
    assert_eq!(usage.detached_bookmarks, 0, "书签已经算在删除的里面");
    assert_eq!(app.roots().await.unwrap()[0].id, shelf);
}

async fn link_root(app: &App, project: &ProjectId) -> RootId {
    app.project(project).await.unwrap().root_id
}

#[tokio::test]
async fn nested_workspaces_list_the_same_project_without_copying_it() {
    for inner_first in [false, true] {
        let bench = Bench::new();
        bench.folder("组/App", &["go.mod"]);
        bench.folder("组/随笔", &["一.md"]);
        bench.folder("外面", &["go.mod"]);
        let app = bench.open();
        let (work, team) = (bench.work(), bench.work().join("组"));
        let mut dirs = [(&work, "组/App"), (&team, "App")];
        if inner_first {
            dirs.reverse();
        }
        let mut found = Vec::new();
        for (dir, rel) in dirs {
            let root = add_root(&app, dir).await;
            let report = scan(&app, &root).await;
            assert_eq!(report.completeness, Completeness::Complete);
            let mut projects = report.projects.into_iter();
            let project = projects.find(|item| item.rel == rel).expect(rel);
            found.push((root, project.project_id));
        }
        assert_eq!(found[0].1, found[1].1, "先扫描里层：{inner_first}");
        assert_eq!(app.projects().await.unwrap().len(), 2);

        // 手工登记过的普通目录，在两边都算作项目。
        let app_id = found[0].1.clone();
        let (outer, inner) = match inner_first {
            true => (&found[1].0, &found[0].0),
            false => (&found[0].0, &found[1].0),
        };
        app.register_folder(inner, "随笔").await.unwrap();
        let report = scan(&app, inner).await;
        assert_eq!(listed(&report), [("App", vec![]), ("随笔", vec![])]);
        let report = scan(&app, outer).await;
        assert_eq!(
            listed(&report),
            [("外面", vec![]), ("组/App", vec![]), ("组/随笔", vec![])]
        );
        assert!(report.folders.iter().all(|item| item.rel != "组/随笔"));

        // 找不到的目录两边都会说明。放回原处之后，扫描任何一边都不再提示。
        let away = bench.outside("借走");
        std::fs::rename(team.join("App"), &away).unwrap();
        for root in [outer, inner] {
            let report = scan(&app, root).await;
            assert_eq!(missing(&report), [(MissingKind::Project, false)]);
            assert_eq!(report.missing[0].project_id, app_id);
        }
        std::fs::rename(&away, team.join("App")).unwrap();
        assert!(scan(&app, inner).await.missing.is_empty());
        assert!(app.last_report(outer).unwrap().missing.is_empty());
    }
}

/// 扫描之后又改到别处或者合并的，不再按扫描当时的样子列出。
#[tokio::test]
async fn the_scan_result_follows_what_has_moved_since() {
    let bench = Bench::new();
    let head = bench.repo("客户/App").commit("一", &[("a.txt", "1\n")]);
    bench.folder("报告", &["报告.md"]);
    let app = bench.open();
    let (root, project) = scan_allowing(&app, &bench.work(), "App").await;
    let project = project.id;
    let added = app.attach_material(&project, &root, "报告", Some(head));
    let report = added.await.unwrap();
    for (from, to) in [("客户", "归档"), ("报告", "评审")] {
        std::fs::rename(bench.work().join(from), bench.work().join(to)).unwrap();
    }
    scan(&app, &root).await;

    let shown = async || {
        let report = app.scan_report(&root).await.unwrap().unwrap();
        let missing = report.missing.iter().map(|item| item.kind);
        let projects = report.projects.iter();
        let projects = projects.map(|item| (item.project_id.clone(), item.rel.clone()));
        (projects.collect::<Vec<_>>(), missing.collect::<Vec<_>>())
    };
    let lost = [MissingKind::Project, MissingKind::Material];
    let (projects, missing) = shown().await;
    assert_ne!(projects[0].0, project, "新位置暂时是另一个项目");
    assert_eq!(missing, lost);

    let moved = app.relocate_project(&project, &root, "归档/App").await;
    moved.unwrap();
    let here = [(project.clone(), "归档/App".to_owned())];
    // 资料还没有找到，仍要列出来。
    assert_eq!(shown().await, (here.to_vec(), lost[1..].to_vec()));
    assert!(!app.overview().await.unwrap().projects[0].missing);

    let moved = app
        .relocate_material(&project, &report, &root, "评审")
        .await;
    moved.unwrap();
    assert_eq!(shown().await, (here.to_vec(), vec![]));
}

/// 工作树的项目登记在另一个工作区。那个工作区移除之后，这里的扫描结果不再提它。
#[tokio::test]
async fn the_scan_result_forgets_projects_of_a_removed_workspace() {
    let bench = Bench::new();
    let repo = bench.repo("主/App");
    repo.commit("一", &[("a.txt", "1\n")]);
    repo.detached_worktree(&bench.work().join("副/App-hotfix"));
    let app = bench.open();
    let (main, project) = scan_allowing(&app, &bench.work().join("主"), "App").await;
    let side = add_root(&app, &bench.work().join("副")).await;
    let report = scan(&app, &side).await;
    assert_eq!(report.linked[0].project_id, project.id);
    app.remove_root(&main).await.unwrap();
    let report = app.scan_report(&side).await.unwrap().unwrap();
    assert_eq!(report.linked, []);
    assert!(app.scan_report(&main).await.unwrap().is_none());
}

#[tokio::test]
async fn a_folder_registered_by_hand_is_listed_as_the_workspace_itself() {
    let bench = Bench::new();
    let notes = bench.folder("笔记", &["一.md"]);
    bench.folder("笔记/附件", &["图.md"]);
    let app = bench.open();
    let outer = add_root(&app, &bench.work()).await;
    let inner = add_root(&app, &notes).await;
    assert_eq!(listed(&scan(&app, &inner).await), []);

    let project = app.register_folder(&outer, "笔记").await.unwrap();
    let check = async |app: &App| {
        let report = scan(app, &inner).await;
        assert_eq!(listed(&report), [("", vec![])]);
        assert_eq!(report.projects[0].project_id, project.id);
        let folders: Vec<_> = report.folders.iter().map(|item| &item.rel[..]).collect();
        assert_eq!(folders, ["附件"], "里面的目录仍然可以单独登记");
        assert_eq!(listed(&scan(app, &outer).await), [("笔记", vec![])]);
        assert_eq!(app.projects().await.unwrap().len(), 1);
    };
    check(&app).await;
    // 从列表移除过的也要列出，用户在这里恢复它。
    let hidden = ProjectEdit {
        hidden: Some(true),
        ..ProjectEdit::default()
    };
    app.edit_project(&project.id, hidden).await.unwrap();
    check(&app).await;
    drop(app);
    check(&bench.open()).await;
}

#[tokio::test]
async fn projects_the_scan_does_not_reach_are_still_listed() {
    let bench = Bench::new();
    // 外层最多向下看两级，也不进入名为 build 的目录。
    let repo = bench.repo("甲/乙/丙/App");
    repo.commit("一", &[("a.txt", "1\n")]);
    repo.detached_worktree(&bench.work().join("甲/乙/丙/App-hotfix"));
    bench.folder("build/工具", &["go.mod"]);
    bench.folder("近处", &["go.mod"]);
    let app = bench.open();
    let outer = add_root(&app, &bench.work()).await;
    assert_eq!(listed(&scan(&app, &outer).await), [("近处", vec![])]);
    let (_, project) = scan_allowing(&app, &bench.work().join("甲/乙/丙"), "App").await;
    let tools = add_root(&app, &bench.work().join("build")).await;
    scan(&app, &tools).await;

    let all = [
        ("build/工具", vec![]),
        ("甲/乙/丙/App", vec!["甲/乙/丙/App-hotfix"]),
        ("近处", vec![]),
    ];
    let report = scan(&app, &outer).await;
    assert_eq!(report.completeness, Completeness::Complete);
    assert_eq!(listed(&report), all);
    // 中途停下时，已经登记的也不会从列表里消失。
    let app = Arc::new(app);
    let (stopper, target) = (Arc::clone(&app), outer.clone());
    let stop = Arc::new(move |event| {
        if matches!(event, ScanEvent::Started { .. }) {
            stopper.cancel_scan(&target);
        }
    });
    let report = app.scan_root(&outer, stop).await.unwrap();
    assert_eq!(report.completeness, Completeness::Cancelled);
    assert_eq!(listed(&report), all);

    // 目录不在了就说明找不到，不再当作这里的项目。
    std::fs::rename(&repo.dir, bench.outside("借走")).unwrap();
    let report = scan(&app, &outer).await;
    assert_eq!(listed(&report), [("build/工具", vec![]), ("近处", vec![])]);
    let gone: Vec<_> = report.missing.iter().map(|item| &item.project_id).collect();
    assert_eq!(gone, [&project.id]);
    let [linked] = &report.linked[..] else {
        panic!("{:?}", report.linked);
    };
    assert_eq!(
        (&linked.rel[..], &linked.project_id),
        ("甲/乙/丙/App-hotfix", &project.id)
    );
}

#[tokio::test]
async fn a_workspace_with_only_worktrees_points_to_their_project() {
    let bench = Bench::new();
    let repo = bench.repo("App");
    repo.commit("一", &[("a.txt", "1\n")]);
    let elsewhere = bench.outside("另一块盘");
    std::fs::create_dir(&elsewhere).unwrap();
    repo.detached_worktree(&elsewhere.join("App-hotfix"));

    let git = RecordingGit::new();
    let app = bench.open_with(git.clone());
    let main = add_root(&app, &bench.work()).await;
    scan(&app, &main).await;
    let project = project_at(&app, "App").await.id;
    let other = add_root(&app, &elsewhere).await;
    let belongs = |rel: &str| LinkedFolder {
        rel: rel.into(),
        project_id: project.clone(),
    };

    // 许可之前根据 `.git` 文件推断，不运行 Git，也不另建一张卡片。
    let report = scan(&app, &other).await;
    assert_eq!(report.completeness, Completeness::Complete);
    assert!(report.projects.is_empty(), "{:?}", report.projects);
    assert_eq!(report.linked, [belongs("App-hotfix")]);
    assert_eq!(git.dirs(), Vec::<std::path::PathBuf>::new());

    // 许可之后再出现的工作树，只扫描它所在的工作区就会登记。
    app.set_git_access(&project, true).await.unwrap();
    assert_eq!(app.worktrees(&project).await.unwrap().len(), 2);
    repo.detached_worktree(&elsewhere.join("App-second"));
    let report = scan(&app, &other).await;
    assert_eq!(
        report.linked,
        [belongs("App-hotfix"), belongs("App-second")]
    );
    assert_eq!(app.worktrees(&project).await.unwrap().len(), 3);
    assert_eq!(app.projects().await.unwrap().len(), 1);

    // 主仓库读不到时说明原因，已经登记的工作树不清理。
    std::fs::remove_dir_all(elsewhere.join("App-second")).unwrap();
    let head = repo.dir.join(".git/HEAD");
    std::fs::rename(&head, bench.outside("HEAD")).unwrap();
    let report = scan(&app, &other).await;
    assert_eq!(report.completeness, Completeness::Partial);
    let [issue] = &report.issues[..] else {
        panic!("{:?}", report.issues);
    };
    assert_eq!(issue.rel, "App-hotfix");
    assert_eq!(issue.code, ErrorCode::NotARepository);
    assert!(issue.message.contains("「App」"), "{}", issue.message);
    assert_eq!(app.worktrees(&project).await.unwrap().len(), 3);
    assert_eq!(missing(&report), [(MissingKind::Worktree, false)]);
    std::fs::rename(bench.outside("HEAD"), head).unwrap();

    // 两处都在同一个工作区里时，仍然并到项目的条目里。
    repo.detached_worktree(&bench.work().join("App-near"));
    let report = scan(&app, &main).await;
    assert_eq!(listed(&report), [("App", vec!["App-near"])]);
    assert!(report.linked.is_empty());
}

fn names(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

/// 项目页上的工作树：在工作区里的和在外面的目录名，以及外面那些里还留着记录的。
async fn trees(app: &App, project: &ProjectId) -> (Vec<String>, Vec<String>, Vec<WorktreeId>) {
    let view = app.project_view(project).await.unwrap();
    let name = |path: &String| Path::new(path).file_name().unwrap().display().to_string();
    let retained = view.retained.into_iter().map(|tree| tree.id);
    (
        view.worktrees.into_iter().map(|tree| tree.name).collect(),
        view.outside.iter().map(name).collect(),
        retained.collect(),
    )
}

#[tokio::test]
async fn a_worktree_left_outside_is_listed_once_and_keeps_its_records() {
    let bench = Bench::new();
    let repo = bench.repo("App");
    repo.commit("一", &[("a.txt", "1\n")]);
    let disk = bench.outside("另一块盘");
    std::fs::create_dir(&disk).unwrap();
    for name in ["App-hotfix", "App-spare"] {
        repo.detached_worktree(&disk.join(name));
    }
    // 经由链接选中的工作区，显示的写法和 Git 列出的不一样。
    let link = bench.outside("快捷方式");
    link_dir(&disk, &link);

    let git = RecordingGit::new();
    let app = bench.open_with(git.clone());
    let (_, project) = scan_allowing(&app, &bench.work(), "App").await;
    let project = project.id;
    let away = add_root(&app, &link).await;
    scan(&app, &away).await;
    let all = names(&["App", "App-hotfix", "App-spare"]);
    assert_eq!(trees(&app, &project).await, (all.clone(), vec![], vec![]));
    let known = app.worktrees(&project).await.unwrap();
    let id = |name: &str| {
        let tree = known.iter().find(|tree| tree.key.name() == name);
        tree.unwrap().id.clone()
    };
    let (hotfix, spare) = (id("App-hotfix"), id("App-spare"));

    // 一个绑定着任务和书签，另一个什么也没有。
    let program = Program::Tool { name: "go".into() };
    let task = TaskDraft {
        seen: None,
        project_id: project.clone(),
        worktree_id: Some(hotfix.clone()),
        name: "测试".into(),
        spec: TaskSpec::new(TaskKind::Once, program, vec!["test".into()]),
    };
    let task = app.save_task(task).await.unwrap();
    let draft = |id, note: &str| BookmarkDraft {
        id,
        project_id: project.clone(),
        worktree_id: Some(hotfix.clone()),
        material_id: None,
        file: None,
        task_id: Some(task.clone()),
        note: note.into(),
    };
    let mark = app.save_bookmark(draft(None, "留着")).await.unwrap();
    let found = async |app: &App| {
        let hits = app.search("App-hotfix").await.unwrap().hits;
        let trees = hits.into_iter().filter(|hit| hit.kind == HitKind::Worktree);
        let card = app.overview().await.unwrap().projects.remove(0);
        (trees.count(), card.worktrees)
    };
    assert_eq!(found(&app).await, (1, 3));

    app.remove_root(&away).await.unwrap();
    let asked = git.dirs().len();
    let main = names(&["App"]);
    let outside = names(&["App-hotfix", "App-spare"]);
    let before = trees(&app, &project).await;
    let records = vec![hotfix.clone(), spare];
    assert_eq!(before, (main.clone(), outside.clone(), records));
    app.refresh_project(&project).await.unwrap();
    // 没有用到的记录清掉了，位置仍然由 Git 列出。
    let settled = (main.clone(), outside, vec![hotfix.clone()]);
    assert_eq!(trees(&app, &project).await, settled);
    assert_eq!(found(&app).await, (0, 1), "只列能打开的");
    drop(app);

    // 重启之后还没有核实过仓库，先只知道留着记录的那一个。
    let app = bench.open_with(git.clone());
    let bound = (main, names(&["App-hotfix"]), vec![hotfix.clone()]);
    assert_eq!(trees(&app, &project).await, bound);
    app.refresh_project(&project).await.unwrap();
    assert_eq!(trees(&app, &project).await, settled);

    // 书签照样核对得出原因，也可以只改备注。不能新建，任务也不能运行。
    let plan = app.preview_resume(&mark.id).await.unwrap();
    assert!(plan.directory.outside);
    assert_eq!(plan.directory.presence, Presence::Unknown);
    assert!(matches!(plan.version, VersionCheck::Unknown { .. }));
    let noted = app.save_bookmark(draft(Some(mark.id.clone()), "改了备注"));
    let noted = noted.await.unwrap();
    assert_eq!(noted.note, "改了备注");
    assert_eq!(
        (noted.worktree_id, noted.head),
        (mark.worktree_id, mark.head)
    );
    assert_eq!(
        (noted.directory, noted.task_id),
        (mark.directory, mark.task_id)
    );
    let refused = app.save_bookmark(draft(None, "新的")).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::OutOfScope);
    let refused = app.prepare_run("main", &task, None).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::OutOfScope);
    let dirs = git.dirs().split_off(asked);
    assert!(!dirs.is_empty());
    assert!(dirs.iter().all(|dir| dir.ends_with("App")), "{dirs:?}");

    // 重新添加之后接着用原来的记录。
    let away = add_root(&app, &link).await;
    let back = (names(&["App", "App-hotfix"]), vec![], vec![]);
    assert_eq!(trees(&app, &project).await, back, "已经不在外面");
    scan(&app, &away).await;
    assert_eq!(trees(&app, &project).await, (all, vec![], vec![]));
    let plan = app.preview_resume(&mark.id).await.unwrap();
    assert!(!plan.directory.outside);
    assert_eq!(plan.directory.presence, Presence::Present);
    assert!(matches!(plan.version, VersionCheck::Same { .. }));
    assert_eq!(plan.task.unwrap().id, task);
}

#[tokio::test]
async fn worktrees_of_a_repository_with_its_data_elsewhere_find_their_project() {
    let bench = Bench::new();
    let dir = bench.folder("App", &[]);
    let data = bench.outside("git数据");
    let place = data.to_str().unwrap();
    git_in(&dir, &["init", "--quiet", "--separate-git-dir", place, "."]);
    let repo = Repo { dir };
    repo.commit("一", &[("a.txt", "1\n")]);
    let app = bench.open();
    let (_, project) = scan_allowing(&app, &bench.work(), "App").await;

    // 从工作树的 `.git` 只能看到数据目录，要靠核实过的登记才知道属于哪个项目。
    let elsewhere = bench.outside("另一块盘");
    std::fs::create_dir(&elsewhere).unwrap();
    repo.detached_worktree(&elsewhere.join("App-hotfix"));
    let other = add_root(&app, &elsewhere).await;
    let report = scan(&app, &other).await;
    assert!(report.issues.is_empty(), "{:?}", report.issues);
    assert_eq!(report.linked.len(), 1, "{:?}", report.projects);
    assert_eq!(report.linked[0].project_id, project.id);
    assert_eq!(app.worktrees(&project.id).await.unwrap().len(), 2);
    assert_eq!(app.projects().await.unwrap().len(), 1);
}

/// 有目录没有读到的一轮不算完整，不能写成刚刚完整扫描过。
#[tokio::test]
async fn only_a_complete_scan_is_remembered_as_one() {
    let bench = Bench::new();
    let repo = bench.repo("组/App");
    repo.commit("一", &[("a.txt", "1\n")]);
    let app = bench.open();
    let (outer, _) = scan_allowing(&app, &bench.work(), "App").await;
    // 两个工作区上次完整扫描的时间，外层的在前。
    let times = async |app: &App| -> Vec<Option<i64>> {
        let roots = app.overview().await.unwrap().roots.into_iter();
        roots.map(|root| root.scanned_ms).collect()
    };
    let complete = scan(&app, &outer).await;
    assert_eq!(complete.completeness, Completeness::Complete);
    assert_eq!(times(&app).await, [Some(complete.finished_ms)]);

    let head = repo.dir.join(".git/HEAD");
    std::fs::rename(&head, bench.outside("HEAD")).unwrap();
    let inner = add_root(&app, &bench.work().join("组")).await;
    for root in [&outer, &inner] {
        let report = scan(&app, root).await;
        assert_eq!(report.completeness, Completeness::Partial);
        assert!(report.finished_ms > complete.finished_ms);
        assert_eq!(times(&app).await, [Some(complete.finished_ms), None]);
    }
    drop(app);
    let app = bench.open();
    assert_eq!(times(&app).await, [Some(complete.finished_ms), None]);

    std::fs::rename(bench.outside("HEAD"), &head).unwrap();
    let report = scan(&app, &inner).await;
    assert_eq!(report.completeness, Completeness::Complete);
    let expected = [Some(complete.finished_ms), Some(report.finished_ms)];
    assert_eq!(times(&app).await, expected);
}
