//! 不启动界面，直接查看扫描与归组结果。
//!
//! ```sh
//! cargo run --example scan -- --sample
//! cargo run --example scan -- D:\work --allow HarborAPI --allow team/App
//! ```
//!
//! 只有写在 `--allow` 后面的项目才会运行只读 Git 查询。可以写相对工作区的位置，目录名在工作区里
//! 只出现一次时也可以只写目录名。有一个对不上或者分不清，就全部不许可，并以错误结束。
//!
//! 结果默认写入临时数据文件，退出后删除。用 `--data` 指定数据目录后会保留下来，桌面版以同一个
//! 目录启动即可看到。

use std::error::Error;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use devdock_core::adapters::clock::SystemClock;
use devdock_core::adapters::git::{GitCli, GitReader};
use devdock_core::adapters::sqlite::{FILE_NAME, ProjectStore};
use devdock_core::app::ScannedProject;
use devdock_core::domain::catalog::{GitAccess, Root};
use devdock_core::domain::marker::Marker;
use devdock_core::domain::material::LinkState;
use devdock_core::{App, sample};

#[tokio::main]
async fn main() -> ExitCode {
    match run(std::env::args().skip(1)).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

pub async fn run(args: impl Iterator<Item = String>) -> Result<(), Box<dyn Error>> {
    let mut dir = None;
    let mut data = None;
    let mut allowed = Vec::new();
    let mut args = args;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--sample" => dir = None,
            "--allow" => allowed.push(args.next().ok_or("--allow 后面需要项目的位置或目录名")?),
            "--data" => data = Some(args.next().ok_or("--data 后面需要数据目录")?),
            path => dir = Some(PathBuf::from(path)),
        }
    }

    let scratch = tempfile::tempdir()?;
    let git = GitCli::detect();
    let program = git.program().map(PathBuf::from);
    let data = data.map_or(scratch.path().to_path_buf(), PathBuf::from);
    std::fs::create_dir_all(&data)?;
    let store = ProjectStore::open(&data.join(FILE_NAME))?;
    let app = App::new(store, Arc::new(git), Arc::new(SystemClock));

    let workspace = match dir {
        Some(dir) => dir,
        None => {
            let workspace = scratch.path().join("sample");
            sample::generate(&program.ok_or("生成样例需要系统 Git")?, None, &workspace)?;
            sample::register(&app, &workspace).await?;
            workspace
        }
    };
    let root = app.add_root(&workspace).await?;
    let found = app.scan_root(&root.id, Arc::new(|_| {})).await?.projects;
    // 先全部对上，再逐个许可。
    let chosen: Result<Vec<_>, _> = allowed
        .iter()
        .map(|given| choose(&root, &found, given))
        .collect();
    for project in chosen? {
        if let Some(issue) = app.set_git_access(&project.project_id, true).await?.issue {
            eprintln!("{}：{issue}", project.name);
        }
    }
    let report = app.scan_root(&root.id, Arc::new(|_| {})).await?;

    println!("工作区 {}（{:?}）", root.display_path, report.completeness);
    for project in app.projects().await? {
        let access = match project.git_access {
            _ if !project.markers.contains(&Marker::Git) => "普通目录",
            GitAccess::Allowed => "已允许 Git 查询",
            GitAccess::Denied => "已拒绝 Git 查询",
            GitAccess::Ask => "尚未许可 Git 查询",
        };
        println!("\n{}  {:?}  {access}", project.name, project.markers);
        for tree in app.worktrees(&project.id).await? {
            let head = tree
                .head
                .as_ref()
                .map_or("尚无提交", |oid| &oid.as_str()[..7]);
            let branch = tree.branch.as_deref().unwrap_or("分离 HEAD");
            println!("  工作树  {head}  {branch}  {}", tree.display_path);
        }
        for path in app.worktrees_outside(&project.id) {
            println!("  工作树  范围外  {path}");
        }
        for item in app.worktrees_held(&project.id) {
            println!("  工作树  登记在「{}」里  {}", item.project, item.path);
        }
        for link in app.materials(&project.id).await? {
            let state = match (link.state, &link.oid) {
                (LinkState::Confirmed, _) => "已确认",
                (LinkState::Ignored, _) => "已忽略",
                (LinkState::Candidate, Some(_)) => "候选  ",
                (LinkState::Candidate, None) => "未解析",
            };
            println!("  资料    {}  {state}  {}", link.hint, link.key.name());
        }
    }
    let plain = report
        .folders
        .iter()
        .filter(|item| item.material_of.is_empty());
    println!("\n普通目录");
    plain.for_each(|item| println!("  {}", item.rel));
    println!("已跳过");
    for item in &report.skipped {
        println!("  {}（{:?}）", item.rel, item.reason);
    }
    for issue in &report.issues {
        println!("问题  {}：{}", issue.rel, issue.message);
    }
    Ok(())
}

/// `--allow` 指的是工作区里的哪个项目。先按相对工作区的位置找，再找只出现一次的目录名。
fn choose<'a>(
    root: &Root,
    found: &'a [ScannedProject],
    given: &str,
) -> Result<&'a ScannedProject, String> {
    let written = if cfg!(windows) {
        given.replace('\\', "/")
    } else {
        given.to_owned()
    };
    let parts = written.split('/').filter(|part| !part.is_empty());
    let parts: Vec<_> = parts.collect();
    // 「.」是工作区自己，它的相对位置是空的。
    let place = match parts.as_slice() {
        ["."] => String::new(),
        [".", rest @ ..] => rest.join("/"),
        all => all.join("/"),
    };
    let exact = found.iter().find(|project| project.rel == place);
    if let Some(exact) = exact.filter(|_| !given.is_empty()) {
        return Ok(exact);
    }
    let name = |project: &ScannedProject| match project.rel.rsplit('/').next() {
        Some("") | None => root.key.name().to_owned(),
        Some(name) => name.to_owned(),
    };
    let mut listed: Vec<_> = found
        .iter()
        .filter(|project| name(project) == place)
        .collect();
    let reason = match listed.as_slice() {
        [only] => return Ok(only),
        [] => {
            listed = found.iter().collect();
            "工作区里没有这个项目。找到的有："
        }
        _ => "不止一个项目叫这个名字，请写出其中一个的位置：",
    };
    let places = listed.iter().map(|project| match project.rel.as_str() {
        "" => "\n  .".to_owned(),
        rel => format!("\n  {rel}"),
    });
    Err(format!(
        "--allow {given}：{reason}{}",
        places.collect::<String>()
    ))
}
