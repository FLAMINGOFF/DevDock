//! 虚构的 HarborAPI 服务，供样例和测试使用。
//!
//! 它只监听本机回环地址，不读写任何文件。参数写法与设计稿中的演示命令一致，其余模式用来
//! 模拟不容易遇到的情况：拒绝退出、留下子进程、输出过多和崩溃。

use std::io::{self, Write};
use std::process::ExitCode;
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::Instant;

const USAGE: &str = "用法：
  harbor-demo demo [-fast] [-listen 127.0.0.1:8080] [-child] [-stubborn]
  harbor-demo test
  harbor-demo flood [行数]
  harbor-demo exit <退出码>
  harbor-demo crash";

/// 不带 -fast 时，启动后这么久才算就绪。
const WARM_UP: Duration = Duration::from_secs(2);

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args[..] {
        ["demo", ref rest @ ..] => demo(rest).await,
        ["idle"] => idle().await,
        ["test"] => test(),
        ["flood"] => flood(u64::MAX),
        ["flood", lines] => flood(lines.parse().unwrap_or(0)),
        ["exit", code] => return ExitCode::from(code.parse::<u8>().unwrap_or(2)),
        ["crash"] => std::process::abort(),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("HarborAPI 出错：{error}");
            ExitCode::FAILURE
        }
    }
}

async fn demo(args: &[&str]) -> io::Result<()> {
    let address = args
        .iter()
        .position(|arg| *arg == "-listen")
        .and_then(|at| args.get(at + 1))
        .unwrap_or(&"127.0.0.1:8080");
    let started = Instant::now();
    let ready_at = if args.contains(&"-fast") {
        started
    } else {
        started + WARM_UP
    };
    let mut stop = StopRequests::new()?;
    let listener = TcpListener::bind(address).await?;
    println!(
        "HarborAPI 演示服务正在监听 http://{}",
        listener.local_addr()?
    );
    let _child = if args.contains(&"-child") {
        Some(spawn_child().await?)
    } else {
        None
    };
    let stubborn = args.contains(&"-stubborn");
    loop {
        tokio::select! {
            accepted = listener.accept() => {
                let (stream, _) = accepted?;
                tokio::spawn(answer(stream, ready_at));
            }
            () = stop.next() => {
                if stubborn {
                    println!("收到停止请求，继续运行。");
                } else {
                    println!("收到停止请求，正在退出。");
                    return Ok(());
                }
            }
        }
    }
}

/// 再启动一个自己。它监听一个随机端口，外部由此判断它是否还在运行。
async fn spawn_child() -> io::Result<tokio::process::Child> {
    let mut child = tokio::process::Command::new(std::env::current_exe()?)
        .arg("idle")
        .stdout(std::process::Stdio::piped())
        .spawn()?;
    let output = child.stdout.take().expect("已设置管道");
    let mut line = String::new();
    BufReader::new(output).read_line(&mut line).await?;
    println!("子进程正在监听 {}", line.trim_end());
    Ok(child)
}

async fn idle() -> io::Result<()> {
    // 停止请求会发给整个进程组。这里不理会，只有被一并回收才会结束。
    let mut stop = StopRequests::new()?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    println!("{}", listener.local_addr()?);
    loop {
        stop.next().await;
    }
}

async fn answer(mut stream: TcpStream, ready_at: Instant) -> io::Result<()> {
    let mut request = Vec::new();
    while !request.ends_with(b"\r\n\r\n") && request.len() < 8 * 1024 {
        request.push(stream.read_u8().await?);
    }
    let request = String::from_utf8_lossy(&request);
    let (status, kind, body) = match request.split(' ').nth(1) {
        Some("/health") if Instant::now() < ready_at => (
            "503 Service Unavailable",
            "application/json",
            r#"{"service":"HarborAPI","status":"starting"}"#,
        ),
        Some("/health") => (
            "200 OK",
            "application/json",
            r#"{"service":"HarborAPI","status":"ok"}"#,
        ),
        Some("/") => (
            "200 OK",
            "text/html; charset=utf-8",
            "<!doctype html><title>HarborAPI</title><h1>HarborAPI 演示服务</h1><p>虚构样例，正在本机运行。</p>",
        ),
        _ => ("404 Not Found", "text/plain", "not found"),
    };
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(body.as_bytes()).await?;
    stream.shutdown().await
}

fn test() -> io::Result<()> {
    for (package, seconds) in [("health", "0.41"), ("manager", "1.08"), ("storage", "0.73")] {
        println!("ok   harbor/internal/{package}\t{seconds}s");
    }
    println!("全部通过（虚构结果）");
    Ok(())
}

/// 两条输出流交替写入，每隔一段夹一个很长的行。
fn flood(lines: u64) -> io::Result<()> {
    let (mut out, mut err) = (io::stdout().lock(), io::stderr().lock());
    let long = "长".repeat(200_000);
    for number in 0..lines {
        writeln!(out, "out {number} {}", "·".repeat(40))?;
        writeln!(err, "err {number}")?;
        if number % 10_000 == 5_000 {
            writeln!(out, "{long}")?;
        }
    }
    writeln!(out, "输出结束")
}

#[cfg(windows)]
struct StopRequests(tokio::signal::windows::CtrlBreak);

#[cfg(windows)]
impl StopRequests {
    fn new() -> io::Result<Self> {
        Ok(Self(tokio::signal::windows::ctrl_break()?))
    }

    async fn next(&mut self) {
        self.0.recv().await;
    }
}

#[cfg(unix)]
struct StopRequests(tokio::signal::unix::Signal);

#[cfg(unix)]
impl StopRequests {
    fn new() -> io::Result<Self> {
        let kind = tokio::signal::unix::SignalKind::terminate();
        Ok(Self(tokio::signal::unix::signal(kind)?))
    }

    async fn next(&mut self) {
        self.0.recv().await;
    }
}
