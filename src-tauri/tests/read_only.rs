//! 只读承诺：查询不改写仓库、不运行仓库指定的程序、不访问远程。

mod support;

use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, SystemTime};

use devdock_core::ErrorCode;
use support::*;

/// 目录中全部文件的内容与修改时间。
fn snapshot(dir: &Path) -> BTreeMap<String, (Vec<u8>, SystemTime)> {
    let mut files = BTreeMap::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(current) = pending.pop() {
        for entry in std::fs::read_dir(&current).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else {
                let modified = path.metadata().unwrap().modified().unwrap();
                let name = path
                    .strip_prefix(dir)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned();
                files.insert(name, (std::fs::read(&path).unwrap(), modified));
            }
        }
    }
    files
}

#[tokio::test]
async fn queries_leave_every_byte_in_place() {
    let bench = Bench::new();
    let repo = bench.repo("App");
    let first = repo.commit("一", &[("a.txt", "1\n"), ("b.txt", "1\n")]);
    let head = repo.commit("二", &[("a.txt", "2\n")]);
    bench.folder(&format!("App-review-{}", short(&first)), &["报告.md"]);
    // 一个文件内容不变但时间变了，Git 平时会趁机刷新索引。
    let touched = std::fs::File::options()
        .append(true)
        .open(repo.dir.join("b.txt"))
        .unwrap();
    touched
        .set_modified(SystemTime::now() + Duration::from_secs(5))
        .unwrap();
    drop(touched);
    repo.write("a.txt", "本地改动\n");

    let before = snapshot(&bench.work());
    let app = bench.open();
    let (root, project) = scan_allowing(&app, &bench.work(), "App").await;
    scan(&app, &root).await;
    let worktree = &app.worktrees(&project.id).await.unwrap()[0];
    let changes = app.local_changes(&project.id, &worktree.id).await.unwrap();
    assert_eq!(changes.summary.files, 1, "内容没变的文件不算改动");
    app.compare_commits(&project.id, &first, &head)
        .await
        .unwrap();
    assert!(
        before == snapshot(&bench.work()),
        "工作区内的文件发生了变化"
    );
}

#[tokio::test]
async fn programs_configured_by_the_repository_do_not_run() {
    let bench = Bench::new();
    let repo = bench.repo("App");
    let first = repo.commit(
        "一",
        &[("a.txt", "1\n"), (".gitattributes", "*.txt diff=probe\n")],
    );
    let head = repo.commit("二", &[("a.txt", "2\n")]);
    repo.write("a.txt", "3\n");

    // 任何一个被执行都会留下痕迹文件。
    let trace = bench.outside("trace");
    let script = bench.outside("probe.sh");
    let text = format!(
        "#!/bin/sh\necho ran >> '{}'\n",
        trace.to_string_lossy().replace('\\', "/")
    );
    std::fs::write(&script, text).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let probe = script.to_string_lossy().replace('\\', "/");
    let hooks = repo.dir.join(".git").join("hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    for name in ["post-index-change", "post-checkout", "fsmonitor-watchman"] {
        std::fs::copy(&script, hooks.join(name)).unwrap();
    }
    for (key, value) in [
        ("core.fsmonitor", probe.as_str()),
        ("diff.external", &probe),
        ("diff.probe.command", &probe),
        ("diff.probe.textconv", &probe),
        ("core.pager", &probe),
        ("log.showSignature", "true"),
        ("gpg.program", &probe),
    ] {
        repo.git(&["config", key, value]);
    }
    // 先证明这些设置本身有效，否则下面的断言没有意义。
    let _ = std::process::Command::new("git")
        .current_dir(&repo.dir)
        .args(["diff", "HEAD"])
        .output();
    assert!(trace.is_file(), "探针没有生效");
    std::fs::remove_file(&trace).unwrap();

    let app = bench.open();
    let (_, project) = scan_allowing(&app, &bench.work(), "App").await;
    let worktree = &app.worktrees(&project.id).await.unwrap()[0];
    app.local_changes(&project.id, &worktree.id).await.unwrap();
    let changes = app
        .compare_commits(&project.id, &first, &head)
        .await
        .unwrap();
    assert_eq!(changes.len(), 1);
    assert!(!trace.exists(), "仓库配置的程序被执行了");
}

#[tokio::test]
async fn missing_objects_are_not_downloaded() {
    let bench = Bench::new();
    let origin = Repo::init(bench.outside("origin"));
    let first = origin.commit("一", &[("a.txt", "1\n")]);
    let head = origin.commit("二", &[("a.txt", "1\n2\n")]);
    origin.git(&["config", "uploadpack.allowFilter", "true"]);
    let url = format!("file://{}", origin.dir.to_string_lossy().replace('\\', "/"));
    git_in(
        &bench.work(),
        &[
            "clone",
            "--quiet",
            "--no-checkout",
            "--filter=blob:none",
            &url,
            "App",
        ],
    );
    let repo = Repo {
        dir: bench.work().join("App"),
    };
    // 本机传输默认受限，这里放开，确保下面是 DevDock 自己拒绝了下载。
    repo.git(&["config", "protocol.file.allow", "always"]);
    let packs = repo.dir.join(".git/objects/pack");
    let before = snapshot(&packs);

    let app = bench.open();
    let (_, project) = scan_allowing(&app, &bench.work(), "App").await;
    let error = app
        .compare_commits(&project.id, &first, &head)
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::GitFailed, "本地证据不足时如实报告");
    assert!(before == snapshot(&packs), "查询触发了下载");

    // 对照：直接使用 Git 会按需下载，说明上面的限制确实起了作用。
    repo.git(&["diff", "--numstat", first.as_str(), head.as_str()]);
    assert!(before != snapshot(&packs));
}

#[tokio::test]
async fn a_broken_marker_does_not_fall_through_to_the_parent_repository() {
    let bench = Bench::new();
    let outer = Repo::init(bench.outside("outer"));
    outer.commit("外层", &[("a.txt", "1\n")]);
    let work = outer.dir.join("work");
    std::fs::create_dir_all(work.join("坏仓库/.git")).unwrap();

    let app = bench.open();
    let root = add_root(&app, &work).await;
    scan(&app, &root).await;
    let project = project_at(&app, "坏仓库").await;
    let outcome = app.set_git_access(&project.id, true).await.unwrap();
    assert_eq!(outcome.issue.unwrap().code, ErrorCode::NotARepository);
    assert!(app.worktrees(&project.id).await.unwrap().is_empty());
}
