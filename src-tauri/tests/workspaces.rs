//! 几个工作区互相嵌套，或者共用同一个仓库：扫描结果各自完整，移除其中一个只带走预览里写明的内容。

mod support;

use devdock_core::App;
use devdock_core::adapters::sqlite::ReviewDecision;
use devdock_core::app::{BookmarkDraft, RootUsage, TaskDraft};
use devdock_core::domain::ids::{MaterialId, ProjectId, RootId};
use devdock_core::domain::material::LinkState;
use devdock_core::domain::task::{Program, TaskKind, TaskSpec};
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
