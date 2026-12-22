//! 扫描代数。

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// 一轮扫描的凭据，只存在于内存。新一轮开始后旧凭据立即失效，迟到的结果因此写不进去。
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
}
