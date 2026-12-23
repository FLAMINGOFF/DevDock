//! 扫描代数与读取的先后顺序。只存在于内存，重启之后不会有迟到的结果。

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use super::ids::{ProjectId, WorktreeId};
use super::location::PathKey;

/// 一轮扫描的凭据。新一轮开始后旧凭据立即失效，迟到的结果因此写不进去。
#[derive(Debug, Clone)]
pub struct Generation {
    number: u64,
    latest: Arc<AtomicU64>,
}

impl Generation {
    pub fn first() -> Self {
        Self {
            number: 1,
            latest: Arc::new(AtomicU64::new(1)),
        }
    }

    /// 开始新一轮，并使此前的凭据全部失效。
    pub fn next(&self) -> Self {
        Self {
            number: self.latest.fetch_add(1, Ordering::SeqCst) + 1,
            latest: Arc::clone(&self.latest),
        }
    }

    pub fn number(&self) -> u64 {
        self.number
    }

    pub fn is_current(&self) -> bool {
        self.latest.load(Ordering::SeqCst) == self.number
    }
}

/// 一次读取说明的是哪个对象。两次读取说的是同一个对象时，以后开始的为准。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Subject {
    /// 公共 Git 目录对应的仓库，以及它的全部工作树。
    Repository(PathKey),
    /// 项目目录现在是哪个仓库。
    Project(ProjectId),
    /// 项目旁边有哪些资料候选。
    Materials(ProjectId),
    /// 工作树现在的分支与 HEAD。
    Worktree(WorktreeId),
}

/// 给每次读取发序号。扫描、单个项目的刷新、重新许可和查看改动共用同一组序号。
///
/// 先开始的读取可能后结束。它看到的是较早的磁盘，写入前用序号认出来，就不会盖掉、更不会清理
/// 后来登记的内容。先后不看系统时间，它可能被调回。
#[derive(Debug, Default)]
pub struct Readings {
    last: AtomicU64,
    written: Arc<Mutex<HashMap<Subject, u64>>>,
}

impl Readings {
    /// 开始一次读取。必须在访问磁盘、仓库和工作区列表之前调用。
    pub fn begin(&self) -> Reading {
        Reading {
            number: self.last.fetch_add(1, Ordering::SeqCst) + 1,
            written: Arc::clone(&self.written),
        }
    }
}

/// 一次读取的序号，写入结果时出示。
#[derive(Debug, Clone)]
pub struct Reading {
    number: u64,
    written: Arc<Mutex<HashMap<Subject, u64>>>,
}

impl Reading {
    pub fn number(&self) -> u64 {
        self.number
    }

    /// 这些对象里，是否已有哪个写入过更晚开始的读取结果。
    pub fn is_outdated(&self, subjects: &[Subject]) -> bool {
        let written = self.written.lock().unwrap();
        subjects
            .iter()
            .any(|subject| written.get(subject).is_some_and(|last| *last > self.number))
    }

    /// 记下这些对象现在以这次读取为准。
    pub fn record(&self, subjects: impl IntoIterator<Item = Subject>) {
        let mut written = self.written.lock().unwrap();
        for subject in subjects {
            let last = written.entry(subject).or_default();
            *last = self.number.max(*last);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starting_a_new_round_expires_older_ones() {
        let first = Generation::first();
        let copy = first.clone();
        assert!(copy.is_current());
        let second = first.next();
        assert!(!first.is_current() && !copy.is_current());
        assert!(second.is_current());
        assert!(second.number() > first.number());
    }

    #[test]
    fn a_reading_is_outdated_only_by_a_later_one_of_the_same_subject() {
        let readings = Readings::default();
        let subject = |name: &str| Subject::Materials(ProjectId::from(name.to_owned()));
        let (early, late) = (readings.begin(), readings.begin());
        early.record([subject("甲")]);
        assert!(!early.is_outdated(&[subject("甲")]));
        assert!(!late.is_outdated(&[subject("甲")]));

        late.record([subject("甲")]);
        assert!(early.is_outdated(&[subject("乙"), subject("甲")]));
        assert!(!early.is_outdated(&[subject("乙")]));
        // 对象不同，互不影响。
        assert!(!early.is_outdated(&[Subject::Project(ProjectId::from("甲".to_owned()))]));

        // 迟到的登记不会把顺序往回改。
        early.record([subject("甲")]);
        assert!(early.is_outdated(&[subject("甲")]));
    }
}
