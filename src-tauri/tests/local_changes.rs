//! 工作树里还没有提交的改动：每个文件只算一次，数量和路径都要对得上。

mod support;

use std::sync::Arc;

use devdock_core::adapters::git::cli::GitLimits;
use devdock_core::adapters::git::{ChangeKind, GitCli, GitReader};
use devdock_core::app::{LocalChanges, LocalFile, LocalSummary, OpenTarget};
use devdock_core::domain::ids::{ProjectId, WorktreeId};
use devdock_core::{App, ErrorCode};
use support::*;

/// 一个已经许可读取的仓库，里面有一次提交。
struct Desk {
    _bench: Bench,
    app: App,
    repo: Repo,
    project: ProjectId,
    tree: WorktreeId,
}

impl Desk {
    async fn new() -> Self {
        Self::with_limits(GitLimits::default()).await
    }

    async fn with_limits(limits: GitLimits) -> Self {
        let bench = Bench::new();
        let repo = bench.repo("App");
        repo.commit("一", &[("保留.txt", "一\n"), ("删除.txt", "一\n")]);
        let git = GitCli::detect();
        let git = GitCli::with_program(git.program().map(Into::into), limits);
        let app = bench.open_with(Arc::new(git));
        let (_, project) = scan_allowing(&app, &bench.work(), "App").await;
        let tree = app.worktrees(&project.id).await.unwrap().remove(0).id;
        Self {
            _bench: bench,
            app,
            repo,
            project: project.id,
            tree,
        }
    }

    async fn changes(&self) -> LocalChanges {
        let found = self.app.local_changes(&self.project, &self.tree).await;
        found.unwrap()
    }

    async fn summary(&self) -> LocalSummary {
        let found = self.app.worktree_status(&self.project, &self.tree).await;
        found.unwrap().summary
    }

    /// 清单里的一项能不能在资源管理器里找到。
    async fn locate(&self, file: &LocalFile) -> Result<std::path::PathBuf, ErrorCode> {
        let target = OpenTarget::Worktree {
            project_id: self.project.clone(),
            worktree_id: self.tree.clone(),
            file: Some(file.path.clone()),
        };
        let found = self.app.resolve_target(&target).await;
        found.map_err(|error| error.code)
    }
}

fn paths(changes: &LocalChanges) -> Vec<&str> {
    changes.files.iter().map(|file| &file.path[..]).collect()
}

#[tokio::test]
async fn a_file_taken_out_of_the_index_is_one_entry_that_can_be_found() {
    let desk = Desk::new().await;
    desk.repo.git(&["rm", "--quiet", "--cached", "保留.txt"]);
    desk.repo.git(&["rm", "--quiet", "删除.txt"]);

    let changes = desk.changes().await;
    assert_eq!(paths(&changes), ["保留.txt", "删除.txt"]);
    let expected = LocalSummary {
        files: 2,
        staged: 2,
        untracked: 1,
        ..LocalSummary::default()
    };
    assert_eq!(changes.summary, expected);
    assert_eq!(desk.summary().await, expected);
    let [kept, gone] = &changes.files[..] else {
        unreachable!()
    };
    // 留在磁盘上的那个同时是暂存的删除和未跟踪，仍然可以定位。
    for (file, untracked) in [(kept, true), (gone, false)] {
        assert_eq!(file.staged.unwrap().kind, ChangeKind::Deleted);
        assert_eq!(file.untracked, untracked);
        assert_eq!(file.unstaged, None);
    }
    assert!(desk.locate(kept).await.unwrap().ends_with("App/保留.txt"));
    assert_eq!(desk.locate(gone).await, Err(ErrorCode::PathMissing));
}

#[tokio::test]
async fn untracked_files_are_listed_one_by_one() {
    let desk = Desk::new().await;
    desk.repo.write("新目录/一.txt", "1");
    desk.repo.write("新目录/深/二 三.txt", "2");
    desk.repo.write("保留.txt", "改\n");
    desk.repo.write(".gitignore", "忽略/\n");
    desk.repo.write("忽略/三.txt", "3");
    // 里面的另一个仓库只作为一个目录列出，Git 不会逐个列出它的文件。
    let inner = Repo::init(desk.repo.dir.join("内层"));
    inner.commit("一", &[("四.txt", "4")]);

    let changes = desk.changes().await;
    let mut listed = paths(&changes);
    listed.sort_unstable();
    let mut expected = [
        ".gitignore",
        "保留.txt",
        "内层/",
        "新目录/一.txt",
        "新目录/深/二 三.txt",
    ];
    expected.sort_unstable();
    assert_eq!(listed, expected);
    let expected = LocalSummary {
        files: 4,
        unstaged: 1,
        untracked: 3,
        untracked_folders: 1,
        ..LocalSummary::default()
    };
    assert_eq!(changes.summary, expected);
    assert_eq!(desk.summary().await, expected);
    for file in &changes.files {
        assert_eq!(file.folder, file.path == "内层/");
        let found = desk.locate(file).await.unwrap();
        assert_eq!(found.is_dir(), file.folder, "{}", file.path);
    }
}

#[tokio::test]
async fn too_many_untracked_files_fall_back_to_their_folder() {
    let desk = Desk::with_limits(GitLimits {
        untracked_bytes: 2_000,
        ..GitLimits::default()
    })
    .await;
    for number in 0..200 {
        desk.repo
            .write(&format!("node_modules/包/{number:03}.js"), "x");
    }
    desk.repo.write("说明.txt", "新的\n");
    desk.repo.write("保留.txt", "改\n");
    let expected = LocalSummary {
        files: 2,
        unstaged: 1,
        untracked: 1,
        untracked_folders: 1,
        ..LocalSummary::default()
    };
    let changes = desk.changes().await;
    assert_eq!(changes.summary, expected);
    assert_eq!(desk.summary().await, expected);
    let folder = changes.files.iter().find(|file| file.folder).unwrap();
    assert_eq!(folder.path, "node_modules/");
    assert!(desk.locate(folder).await.unwrap().is_dir());

    // 忽略它之后，恢复成逐个列出。
    desk.repo.write(".gitignore", "node_modules/\n");
    let changes = desk.changes().await;
    assert_eq!(changes.summary.untracked_folders, 0);
    assert_eq!(changes.summary.untracked, 2);
}

#[tokio::test]
async fn a_listing_that_is_still_too_long_is_reported_instead_of_guessed() {
    let desk = Desk::with_limits(GitLimits {
        output_bytes: 1_000,
        untracked_bytes: 1_000,
        ..GitLimits::default()
    })
    .await;
    for number in 0..200 {
        desk.repo.write(&format!("新{number}.txt"), "x");
    }
    // 连目录也列不下时如实报告，不给出一个不完整的数量。
    let found = desk.app.local_changes(&desk.project, &desk.tree).await;
    assert!(found.is_err(), "{found:?}");
}
