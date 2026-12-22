//! 受管进程树：成员归属、正常退出、强制回收，以及 DevDock 自己异常退出时的回收。

use std::io::{BufRead, BufReader, Read};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use devdock_core::adapters::process::{Launch, LaunchError, Launched, system};
use devdock_core::domain::run::{PortClaim, PortSignal};

const DEMO: &str = env!("CARGO_BIN_EXE_harbor-demo");
const PATIENCE: Duration = Duration::from_secs(20);

fn launch(args: &[&str]) -> Launched {
    let args: Vec<_> = args.iter().map(|arg| (*arg).to_owned()).collect();
    let dir = std::env::temp_dir();
    system()
        .launch(&Launch {
            program: Path::new(DEMO),
            args: &args,
            dir: &dir,
        })
        .unwrap()
}

/// 读到含有 `text` 的一行，返回它后面的部分。
fn after(output: &mut impl BufRead, text: &str) -> String {
    loop {
        let mut line = String::new();
        assert_ne!(
            output.read_line(&mut line).unwrap(),
            0,
            "没有等到「{text}」"
        );
        if let Some((_, rest)) = line.split_once(text) {
            return rest.trim().to_owned();
        }
    }
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !done() {
        assert!(Instant::now() < deadline, "没有等到：{what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn answers(address: &str) -> bool {
    let address: SocketAddr = address.parse().unwrap();
    TcpStream::connect_timeout(&address, Duration::from_secs(1)).is_ok()
}

fn port(address: &str) -> u16 {
    address.parse::<SocketAddr>().unwrap().port()
}

fn claim(launched: &Launched, port: u16) -> PortSignal {
    let listeners = system().listeners(port).unwrap();
    PortClaim::of(&listeners, &launched.tree.members().unwrap()).signal
}

/// 启动演示服务和它的子进程，返回两者监听的地址。
fn family() -> (Launched, String, String) {
    let mut launched = launch(&["demo", "-fast", "-child", "-listen", "127.0.0.1:0"]);
    let mut output = BufReader::new(std::mem::replace(
        &mut launched.stdout,
        Box::new(std::io::empty()),
    ));
    let service = after(&mut output, "http://");
    let child = after(&mut output, "子进程正在监听 ");
    // 继续读取，免得管道写满。
    std::thread::spawn(move || std::io::copy(&mut output, &mut std::io::sink()));
    (launched, service, child)
}

#[test]
fn stopping_ends_the_whole_tree_and_nothing_else() {
    let mut outsider = Command::new(DEMO)
        .args(["demo", "-fast", "-listen", "127.0.0.1:0"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut output = BufReader::new(outsider.stdout.take().unwrap());
    let outside = after(&mut output, "http://");

    let (launched, service, child) = family();
    assert!(launched.tree.members().unwrap().len() >= 2);
    assert_eq!(claim(&launched, port(&service)), PortSignal::Owned);
    assert_eq!(claim(&launched, port(&child)), PortSignal::Owned);
    assert_eq!(claim(&launched, port(&outside)), PortSignal::Foreign);
    let listeners = system().listeners(port(&outside)).unwrap();
    let name = system().program_name(listeners[0].pid.unwrap()).unwrap();
    assert!(name.starts_with("harbor-demo"), "{name}");

    launched.tree.kill().unwrap();
    launched.tree.wait().unwrap();
    until("进程树清空", || {
        launched.tree.members().unwrap().is_empty()
    });
    until("子进程的端口关闭", || !answers(&child));
    assert!(!answers(&service));
    assert_eq!(claim(&launched, port(&service)), PortSignal::Closed);

    assert!(answers(&outside), "无关的程序应继续运行");
    outsider.kill().unwrap();
    outsider.wait().unwrap();
}

#[test]
fn members_that_outlive_the_first_process_are_still_known() {
    let (launched, service, child) = family();
    assert!(launched.tree.interrupt());
    assert_eq!(launched.tree.wait().unwrap(), Some(0));
    assert!(!answers(&service));
    // 演示服务自己退出了，它的子进程不理会停止请求。
    assert_eq!(launched.tree.members().unwrap().len(), 1);
    assert!(answers(&child));
    drop(launched);
    until("子进程随进程树一起结束", || !answers(&child));
}

#[test]
fn a_program_may_ignore_the_request_but_not_the_kill() {
    let mut launched = launch(&["demo", "-stubborn", "-listen", "127.0.0.1:0"]);
    let mut output = BufReader::new(&mut launched.stdout);
    let service = after(&mut output, "http://");
    assert!(launched.tree.interrupt());
    after(&mut output, "继续运行");
    assert!(answers(&service));
    launched.tree.kill().unwrap();
    assert_ne!(launched.tree.wait().unwrap(), Some(0));
    until("端口关闭", || !answers(&service));
}

#[test]
fn exit_codes_and_output_are_passed_through() {
    let mut launched = launch(&["exit", "7"]);
    assert_eq!(launched.tree.wait().unwrap(), Some(7));
    assert_eq!(launched.tree.wait().unwrap(), Some(7));
    let mut text = String::new();
    launched.stdout.read_to_string(&mut text).unwrap();
    assert_eq!(text, "");

    let mut launched = launch(&["包含 空格 和 \"引号\" 的参数", "\\"]);
    launched.stderr.read_to_string(&mut text).unwrap();
    assert!(text.contains("用法"));
    assert_eq!(launched.tree.wait().unwrap(), Some(2));
}

#[test]
fn files_that_are_not_programs_do_not_start() {
    let dir = tempfile::tempdir().unwrap();
    let fake = dir.path().join("fake.exe");
    std::fs::write(&fake, "不是程序").unwrap();
    let missing = dir.path().join("missing.exe");
    for program in [&fake, &missing] {
        let result = system().launch(&Launch {
            program,
            args: &[],
            dir: dir.path(),
        });
        assert!(matches!(result, Err(LaunchError::Create(_))));
    }
}

#[test]
fn a_port_without_listeners_has_none() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let found = system().listeners(port).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].pid, Some(std::process::id()));
    drop(listener);
    until("端口关闭", || {
        system().listeners(port).unwrap().is_empty()
    });
}

/// 在另一个进程里扮演 DevDock：启动演示服务，报告地址，然后一直等待。
#[test]
#[ignore = "由 a_crash_of_devdock_leaves_nothing_behind 启动"]
fn host() {
    let (_launched, service, child) = family();
    println!("服务 {service} 子进程 {child} 完毕");
    std::thread::sleep(PATIENCE * 3);
}

/// 只有 Windows 的 Job 能在 DevDock 被强行结束时代为回收。
#[test]
#[cfg(windows)]
fn a_crash_of_devdock_leaves_nothing_behind() {
    use std::os::windows::process::CommandExt;
    // 正式版没有控制台，这里也让扮演者没有控制台。
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    let mut host = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "host", "--ignored", "--nocapture"])
        .stdout(Stdio::piped())
        .creation_flags(DETACHED_PROCESS)
        .spawn()
        .unwrap();
    let mut output = BufReader::new(host.stdout.take().unwrap());
    let line = after(&mut output, "服务 ");
    let (service, rest) = line.split_once(" 子进程 ").unwrap();
    let child = rest.trim_end_matches(" 完毕");
    assert!(answers(service) && answers(child));

    host.kill().unwrap();
    host.wait().unwrap();
    until("服务和子进程都被系统回收", || {
        !answers(service) && !answers(child)
    });
}
