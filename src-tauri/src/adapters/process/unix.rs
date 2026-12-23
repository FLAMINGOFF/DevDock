//! 用进程组管理进程树，仅供开发时使用。
//!
//! 进程可以离开进程组，DevDock 异常退出时系统也不会代为回收，因此 Linux 和 macOS 还不是
//! 受支持的平台。

use std::io::{self, BufRead, BufReader};
use std::net::IpAddr;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

use rustix::process::{Pid, Signal, WaitId, WaitIdOptions, kill_process_group, waitid};

use super::{Launch, LaunchError, Launched, ProcessSupervisor, ProcessTree};
use crate::domain::run::Listener;

pub struct System;

impl ProcessSupervisor for System {
    fn launch(&self, launch: &Launch<'_>) -> Result<Launched, LaunchError> {
        let mut child = Command::new(launch.program)
            .args(launch.args)
            .current_dir(launch.dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0)
            .spawn()
            .map_err(LaunchError::Create)?;
        let stdout = child.stdout.take().expect("已设置管道");
        let stderr = child.stderr.take().expect("已设置管道");
        Ok(Launched {
            tree: Arc::new(Group {
                id: Pid::from_child(&child),
                root: Mutex::new(child),
            }),
            stdout: Box::new(stdout),
            stderr: Box::new(stderr),
        })
    }

    fn listeners(&self, port: u16) -> io::Result<Vec<Listener>> {
        let mut found = Vec::new();
        for table in ["/proc/net/tcp", "/proc/net/tcp6"] {
            // 系统关闭了 IPv6 时没有第二张表。
            let Ok(file) = std::fs::File::open(table) else {
                continue;
            };
            for line in BufReader::new(file).lines() {
                found.extend(listening(&line?).filter(|(_, at, _)| *at == port));
            }
        }
        Ok(found
            .into_iter()
            .map(|(address, _, inode)| Listener {
                address,
                pid: owner_of(&inode),
            })
            .collect())
    }

    fn program_name(&self, pid: u32) -> Option<String> {
        let name = std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
        Some(name.trim_end().to_owned())
    }
}

struct Group {
    /// 根进程的编号，也是进程组的编号。根进程在丢弃之前一直不回收，所以编号不会被重用。
    id: Pid,
    root: Mutex<Child>,
}

impl ProcessTree for Group {
    fn wait(&self) -> io::Result<Option<i32>> {
        let options = WaitIdOptions::EXITED | WaitIdOptions::NOWAIT;
        loop {
            match waitid(WaitId::Pid(self.id), options) {
                Ok(status) => return Ok(status.and_then(|status| status.exit_status())),
                Err(rustix::io::Errno::INTR) => {}
                Err(error) => return Err(error.into()),
            }
        }
    }

    fn interrupt(&self) -> bool {
        kill_process_group(self.id, Signal::TERM).is_ok()
    }

    fn kill(&self) -> io::Result<()> {
        Ok(kill_process_group(self.id, Signal::KILL)?)
    }

    fn members(&self) -> io::Result<Vec<u32>> {
        let group = self.id.as_raw_nonzero().to_string();
        let mut members = Vec::new();
        for pid in process_ids()? {
            let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
                continue;
            };
            // 程序名可能含有空格和括号，它之后依次是状态、父进程和进程组。
            let Some((_, rest)) = stat.rsplit_once(") ") else {
                continue;
            };
            let mut fields = rest.split(' ');
            let state = fields.next();
            if fields.nth(1) == Some(&group[..]) && !matches!(state, Some("Z" | "X")) {
                members.push(pid);
            }
        }
        Ok(members)
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        let _ = self.kill();
        let _ = self.root.get_mut().unwrap().wait();
    }
}

fn process_ids() -> io::Result<Vec<u32>> {
    Ok(std::fs::read_dir("/proc")?
        .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse().ok())
        .collect())
}

/// 解析连接表的一行，只返回处于监听状态的地址、端口和套接字编号。
fn listening(line: &str) -> std::option::IntoIter<(IpAddr, u16, String)> {
    let parse = || {
        let fields: Vec<_> = line.split_whitespace().collect();
        let (address, port) = fields.get(1)?.split_once(':')?;
        if fields.get(3) != Some(&"0A") {
            return None;
        }
        // 每 4 个字节按本机字节序写成一个数。
        let mut bytes = Vec::new();
        for start in (0..address.len()).step_by(8) {
            let word = u32::from_str_radix(address.get(start..start + 8)?, 16).ok()?;
            bytes.extend(word.to_ne_bytes());
        }
        let address = match bytes.len() {
            4 => IpAddr::from(<[u8; 4]>::try_from(bytes).ok()?),
            _ => IpAddr::from(<[u8; 16]>::try_from(bytes).ok()?).to_canonical(),
        };
        let port = u16::from_str_radix(port, 16).ok()?;
        Some((address, port, (*fields.get(9)?).to_owned()))
    };
    parse().into_iter()
}

fn owner_of(inode: &str) -> Option<u32> {
    let wanted = format!("socket:[{inode}]");
    process_ids().ok()?.into_iter().find(|pid| {
        let Ok(files) = std::fs::read_dir(format!("/proc/{pid}/fd")) else {
            return false;
        };
        files
            .flatten()
            .filter_map(|file| std::fs::read_link(file.path()).ok())
            .any(|target| target == Path::new(&wanted))
    })
}

#[cfg(test)]
mod tests {
    use std::net::{Ipv4Addr, Ipv6Addr};

    use super::*;

    #[test]
    fn connection_tables_list_listening_addresses() {
        let parse = |line: &str| listening(line).next();
        let v4 =
            "0: 0100007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000  0 0 4242 1";
        assert_eq!(
            parse(v4),
            Some((Ipv4Addr::LOCALHOST.into(), 8080, "4242".into()))
        );
        let v6 = "0: 00000000000000000000000001000000:1F90 00000000000000000000000000000000:0000 0A 0:0 0:0 0 0 0 7 1";
        assert_eq!(
            parse(v6),
            Some((Ipv6Addr::LOCALHOST.into(), 8080, "7".into()))
        );
        assert_eq!(parse(&v4.replace(" 0A ", " 01 ")), None);
        assert_eq!(parse("sl local_address rem_address st"), None);
    }
}
