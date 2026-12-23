//! 变化通知。
//!
//! 界面先取带序号的快照，再按序接收变化并重新读取受影响的部分。通知只说明哪里变了，不携带
//! 数据，因此重复或合并都没有影响。发现序号缺口时重新取全部快照即可。

use std::sync::Mutex;

use serde::Serialize;
use tokio::sync::broadcast;
use ts_rs::TS;

use crate::domain::ids::{ProjectId, RootId, WorktreeId};

const BACKLOG: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Update {
    pub seq: u64,
    pub change: Change,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Change {
    /// 工作区、项目列表或书签。
    Catalog,
    /// 某个项目的仓库、工作树或资料。
    Project { project_id: ProjectId },
    /// 工作树里的文件，本地改动需要重新读取。
    Worktree {
        project_id: ProjectId,
        worktree_id: WorktreeId,
    },
    /// 某个项目的任务，或其中一次运行的状态。
    Tasks { project_id: ProjectId },
    /// 某个工作区开始或结束扫描。结束后，其中各项目的资料和目录状态都可能变了。
    Scan { root_id: RootId, running: bool },
}

pub(super) struct Updates {
    seq: Mutex<u64>,
    sender: broadcast::Sender<Update>,
}

impl Default for Updates {
    fn default() -> Self {
        Self {
            seq: Mutex::new(0),
            sender: broadcast::channel(BACKLOG).0,
        }
    }
}

impl Updates {
    pub fn publish(&self, change: Change) {
        let mut seq = self.seq.lock().unwrap();
        *seq += 1;
        // 没有订阅者时发送会失败，不需要处理。
        let _ = self.sender.send(Update { seq: *seq, change });
    }

    pub fn seq(&self) -> u64 {
        *self.seq.lock().unwrap()
    }

    pub fn subscribe(&self) -> Subscription {
        Subscription(self.sender.subscribe())
    }
}

pub struct Subscription(broadcast::Receiver<Update>);

impl Subscription {
    /// 接收方落后太多时会丢掉最旧的通知，由序号缺口体现。应用关闭后返回空。
    pub async fn next(&mut self) -> Option<Update> {
        loop {
            match self.0.recv().await {
                Ok(update) => return Some(update),
                Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => return None,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_slow_reader_sees_a_gap_instead_of_blocking_writers() {
        let updates = Updates::default();
        let mut reader = updates.subscribe();
        updates.publish(Change::Catalog);
        assert_eq!(reader.next().await.unwrap().seq, 1);
        for _ in 0..BACKLOG + 10 {
            updates.publish(Change::Catalog);
        }
        assert!(reader.next().await.unwrap().seq > 2);
        let last = updates.seq();
        drop(updates);
        let mut seen = 0;
        while let Some(update) = reader.next().await {
            seen = update.seq;
        }
        assert_eq!(seen, last);
    }
}
