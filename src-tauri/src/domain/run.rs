//! 一次运行的状态规则。只做判断，不启动进程，也不访问网络。
//!
//! 进程存活、端口监听和应用就绪是三个独立信号。只有能证明端口属于本次运行、并且检查通过，
//! 才算就绪。

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::ids::{ProjectId, RunId, TaskId, WorktreeId};
use super::task::{Ready, TaskKind};
use crate::error::ErrorCode;

/// 就绪之后，连续失败这么多次才算不再就绪。
const TOLERATED_FAILURES: u32 = 3;

/// 运行摘要。名称、版本和目录是启动时的快照，不随后来的改动变化。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunRecord {
    pub id: RunId,
    pub project_id: ProjectId,
    pub task_id: TaskId,
    pub task_revision: u32,
    pub task_name: String,
    pub worktree_id: Option<WorktreeId>,
    pub cwd_display_path: String,
    pub started_ms: i64,
    pub end: Option<RunEnd>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RunEnd {
    pub ended_ms: i64,
    pub outcome: Outcome,
    /// 没有启动、或由系统信号结束时为空。
    pub exit_code: Option<i32>,
    /// 失败不是由退出码说明时的原因。
    pub error: Option<ErrorCode>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum Outcome {
    Succeeded,
    Failed,
    /// 由用户停止。
    Stopped,
    /// DevDock 没有正常退出，不知道最后的结果。
    Interrupted,
}

impl Outcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
            Self::Stopped => "stopped",
            Self::Interrupted => "interrupted",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "succeeded" => Some(Self::Succeeded),
            "failed" => Some(Self::Failed),
            "stopped" => Some(Self::Stopped),
            "interrupted" => Some(Self::Interrupted),
            _ => None,
        }
    }

    /// 根进程退出后的结论。服务不应该自己退出，所以退出码为零也算失败。
    pub fn of(kind: TaskKind, stopped: bool, exit_code: Option<i32>) -> (Self, Option<ErrorCode>) {
        match (kind, exit_code) {
            _ if stopped => (Self::Stopped, None),
            (TaskKind::Once, Some(0)) => (Self::Succeeded, None),
            (TaskKind::Once, _) => (Self::Failed, None),
            (TaskKind::Service, _) => (Self::Failed, Some(ErrorCode::ServiceExited)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    /// 已登记，正在创建进程。
    Starting,
    Running,
    /// 端口属于本次运行，并且检查通过。
    Ready,
    Stopping,
    Ended,
}

/// 本机正在监听某个端口的一个地址。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Listener {
    pub address: IpAddr,
    /// 系统没有说明是谁时为空。
    pub pid: Option<u32>,
}

impl Listener {
    /// 能否从本机回环地址连接到它。
    pub fn reaches_loopback(&self) -> bool {
        self.address.is_loopback() || self.address.is_unspecified()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum PortSignal {
    /// 还没有程序在监听。
    Closed,
    /// 由本次运行的进程监听。
    Owned,
    /// 由其他程序监听。
    Foreign,
    /// 有程序在监听，但不能确定是谁。
    Unknown,
}

/// 从回环地址连接端口时，由谁应答。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortClaim {
    pub signal: PortSignal,
    /// 能证明由本次运行应答的回环地址。
    pub addresses: Vec<IpAddr>,
}

impl PortClaim {
    pub fn of(listeners: &[Listener], members: &[u32]) -> Self {
        let at = |address: IpAddr| -> Vec<Option<u32>> {
            let found = listeners.iter().filter(|item| item.address == address);
            found.map(|item| item.pid).collect()
        };
        let any = |v4: Ipv4Addr| at(v4.into());
        let any6 = |v6: Ipv6Addr| at(v6.into());
        // 系统优先选择地址写得最具体的监听者。没有 IPv4 监听者时，双栈的 [::] 也会应答。
        let first =
            |options: [Vec<Option<u32>>; 3]| options.into_iter().find(|pids| !pids.is_empty());
        let v4 = first([
            any(Ipv4Addr::LOCALHOST),
            any(Ipv4Addr::UNSPECIFIED),
            any6(Ipv6Addr::UNSPECIFIED),
        ]);
        let v6 = first([
            any6(Ipv6Addr::LOCALHOST),
            any6(Ipv6Addr::UNSPECIFIED),
            Vec::new(),
        ]);
        let owned = |pids: &Vec<Option<u32>>| {
            pids.iter()
                .all(|pid| pid.is_some_and(|pid| members.contains(&pid)))
        };
        let mut addresses = Vec::new();
        if v4.as_ref().is_some_and(owned) {
            addresses.push(Ipv4Addr::LOCALHOST.into());
        }
        if v6.as_ref().is_some_and(owned) {
            addresses.push(Ipv6Addr::LOCALHOST.into());
        }
        let known: Vec<_> = [v4, v6].into_iter().flatten().flatten().collect();
        let ours = |pid: &Option<u32>| pid.is_some_and(|pid| members.contains(&pid));
        let signal = if !addresses.is_empty() {
            PortSignal::Owned
        } else if known.is_empty() {
            PortSignal::Closed
        } else if known.iter().any(|pid| pid.is_none() || ours(pid)) {
            PortSignal::Unknown
        } else {
            PortSignal::Foreign
        };
        Self { signal, addresses }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum Health {
    /// 还在等待时间内。
    Waiting,
    Passed,
    Failed {
        reason: String,
    },
}

/// 逐次检查的累计结论。
#[derive(Debug)]
pub struct Readiness {
    timeout: Duration,
    failures: u32,
    health: Health,
}

impl Readiness {
    pub fn new(rule: &Ready) -> Self {
        Self {
            timeout: Duration::from_millis(rule.timeout_ms()),
            failures: 0,
            health: Health::Waiting,
        }
    }

    /// 记录一次检查。`elapsed` 是启动以来的时间。
    pub fn observe(&mut self, elapsed: Duration, result: Result<(), String>) {
        self.health = match (result, &self.health) {
            (Ok(()), _) => {
                self.failures = 0;
                Health::Passed
            }
            (Err(reason), before) => {
                self.failures += 1;
                match before {
                    Health::Passed if self.failures < TOLERATED_FAILURES => Health::Passed,
                    Health::Waiting if elapsed < self.timeout => Health::Waiting,
                    _ => Health::Failed { reason },
                }
            }
        };
    }

    pub fn health(&self) -> &Health {
        &self.health
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    const OURS: u32 = 10;
    const OTHER: u32 = 99;

    fn listener(address: &str, pid: impl Into<Option<u32>>) -> Listener {
        Listener {
            address: address.parse().unwrap(),
            pid: pid.into(),
        }
    }

    fn claim(listeners: &[Listener]) -> (PortSignal, Vec<String>) {
        let claim = PortClaim::of(listeners, &[OURS, 11]);
        let addresses = claim.addresses.iter().map(IpAddr::to_string).collect();
        (claim.signal, addresses)
    }

    #[test]
    fn a_port_is_ours_only_when_every_possible_responder_is() {
        assert_eq!(claim(&[]), (PortSignal::Closed, vec![]));
        assert_eq!(
            claim(&[listener("127.0.0.1", OURS)]),
            (PortSignal::Owned, vec!["127.0.0.1".into()])
        );
        assert_eq!(
            claim(&[listener("127.0.0.1", OTHER)]),
            (PortSignal::Foreign, vec![])
        );
        assert_eq!(
            claim(&[listener("127.0.0.1", None)]),
            (PortSignal::Unknown, vec![])
        );
        // 同一地址上还有别的程序，说不清谁会应答。
        assert_eq!(
            claim(&[listener("0.0.0.0", OURS), listener("0.0.0.0", OTHER)]),
            (PortSignal::Unknown, vec![])
        );
    }

    #[test]
    fn the_most_specific_address_answers() {
        // 外部程序占着 127.0.0.1，我们监听 0.0.0.0 也收不到连接。
        assert_eq!(
            claim(&[listener("0.0.0.0", OURS), listener("127.0.0.1", OTHER)]),
            (PortSignal::Foreign, vec![])
        );
        assert_eq!(
            claim(&[listener("0.0.0.0", OTHER), listener("127.0.0.1", OURS)]),
            (PortSignal::Owned, vec!["127.0.0.1".into()])
        );
        // 只有 IPv6 的那一半是我们的，链接和检查也只走那一半。
        assert_eq!(
            claim(&[listener("127.0.0.1", OTHER), listener("::1", OURS)]),
            (PortSignal::Owned, vec!["::1".into()])
        );
        assert_eq!(
            claim(&[listener("::", OURS)]),
            (PortSignal::Owned, vec!["127.0.0.1".into(), "::1".into()])
        );
        assert_eq!(
            claim(&[listener("192.168.1.5", OTHER)]),
            (PortSignal::Closed, vec![])
        );
    }

    #[test]
    fn readiness_survives_a_blip_but_not_repeated_failures() {
        let rule = Ready::Http {
            path: "/health".into(),
            status: 200,
            json_equals: BTreeMap::new(),
            timeout_ms: 1_000,
        };
        let fail = || Err("连接被拒绝".to_owned());
        let failed = Health::Failed {
            reason: "连接被拒绝".into(),
        };
        let mut readiness = Readiness::new(&rule);
        readiness.observe(Duration::from_millis(500), fail());
        assert_eq!(readiness.health(), &Health::Waiting);
        readiness.observe(Duration::from_millis(1_000), fail());
        assert_eq!(readiness.health(), &failed);

        // 超时之后仍然可以变为就绪。
        readiness.observe(Duration::from_secs(5), Ok(()));
        assert_eq!(readiness.health(), &Health::Passed);
        readiness.observe(Duration::from_secs(6), fail());
        readiness.observe(Duration::from_secs(7), fail());
        assert_eq!(readiness.health(), &Health::Passed);
        readiness.observe(Duration::from_secs(8), fail());
        assert_eq!(readiness.health(), &failed);
    }

    #[test]
    fn outcomes_follow_the_kind_of_task() {
        use Outcome::*;
        use TaskKind::*;
        assert_eq!(Outcome::of(Once, false, Some(0)), (Succeeded, None));
        assert_eq!(Outcome::of(Once, false, Some(2)), (Failed, None));
        assert_eq!(Outcome::of(Once, false, None), (Failed, None));
        assert_eq!(Outcome::of(Once, true, Some(0)), (Stopped, None));
        assert_eq!(
            Outcome::of(Service, false, Some(0)),
            (Failed, Some(ErrorCode::ServiceExited))
        );
        for outcome in [Succeeded, Failed, Stopped, Interrupted] {
            assert_eq!(Outcome::parse(outcome.as_str()), Some(outcome));
        }
    }
}
