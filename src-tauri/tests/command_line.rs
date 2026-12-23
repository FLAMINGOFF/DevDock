//! 命令行示例的 `--allow`。直接调用示例的入口，不另外编译和启动程序。

mod support;

#[allow(dead_code)]
#[path = "../examples/scan.rs"]
mod scan;

use devdock_core::domain::catalog::GitAccess;
use support::*;

/// 用留下来的数据文件核对许可。
async fn allow(bench: &Bench, names: &[&str]) -> Result<(), String> {
    let data = bench.database().parent().unwrap().to_path_buf();
    let mut args = vec![bench.work().display().to_string()];
    args.extend(["--data".into(), data.display().to_string()]);
    for name in names {
        args.extend(["--allow".into(), (*name).to_owned()]);
    }
    let result = scan::run(args.into_iter()).await;
    result.map_err(|error| error.to_string())
}

/// 已经许可 Git 查询的项目，相对工作区的位置。
async fn allowed(bench: &Bench) -> Vec<String> {
    let app = bench.open();
    let root = app.roots().await.unwrap().remove(0);
    let mut found: Vec<_> = app
        .projects()
        .await
        .unwrap()
        .into_iter()
        .filter(|project| project.git_access == GitAccess::Allowed)
        .map(|project| root.key.relative(&project.key).unwrap())
        .collect();
    found.sort();
    found
}

#[tokio::test]
async fn a_name_shared_by_several_projects_allows_none_of_them() {
    let bench = Bench::new();
    for name in ["one/App", "two/App", "Other"] {
        bench.repo(name).commit("init", &[]);
    }
    // 前一个名字没有问题，也要等全部对上才许可。
    let error = allow(&bench, &["Other", "App"]).await.unwrap_err();
    assert!(error.contains("one/App") && error.contains("two/App"));
    assert!(!error.contains("Other"), "{error}");
    let error = allow(&bench, &["Other", "Missing"]).await.unwrap_err();
    assert!(error.contains("one/App") && error.contains("Other"));
    assert!(allow(&bench, &[""]).await.is_err());
    assert!(allowed(&bench).await.is_empty());

    allow(&bench, &["two/App", "Other"]).await.unwrap();
    assert_eq!(allowed(&bench).await, ["Other", "two/App"]);
}

#[tokio::test]
async fn an_exact_place_wins_over_the_same_name_deeper_down() {
    let bench = Bench::new();
    for name in ["App", "team/App"] {
        bench.repo(name).commit("init", &[]);
    }
    allow(&bench, &["App"]).await.unwrap();
    assert_eq!(allowed(&bench).await, ["App"]);
    let written = if cfg!(windows) {
        r".\team\App\"
    } else {
        "./team/App/"
    };
    allow(&bench, &[written]).await.unwrap();
    assert_eq!(allowed(&bench).await, ["App", "team/App"]);
}

#[tokio::test]
async fn a_project_in_another_workspace_is_never_picked() {
    let bench = Bench::new();
    bench.repo("App").commit("init", &[]);
    Repo::init(bench.outside("other").join("Tool")).commit("init", &[]);
    let app = bench.open();
    let other = add_root(&app, &bench.outside("other")).await;
    scan(&app, &other).await;
    let error = allow(&bench, &["Tool"]).await.unwrap_err();
    assert!(error.contains("\n  App"), "{error}");
    assert_eq!(project_at(&app, "Tool").await.git_access, GitAccess::Ask);
}

#[tokio::test]
async fn the_workspace_itself_can_be_the_project() {
    let bench = Bench::new();
    bench
        .repo("")
        .commit("init", &[("go.mod", "module demo\n")]);
    allow(&bench, &["."]).await.unwrap();
    assert_eq!(allowed(&bench).await, [""]);
}
