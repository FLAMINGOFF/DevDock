//! 文件变化监听。只转述系统事件，不解释含义。

use std::path::Path;

use notify::event::ModifyKind;
use notify::{Config, Event, EventKind, EventKindMask, RecommendedWatcher, RecursiveMode, Watcher};

use crate::error::{AppError, AppResult, ErrorCode};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Depth {
    /// 只看目录的第一层。
    Entries,
    Tree,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seen<'a> {
    /// 这个位置出现、消失或改名。
    Entry(&'a Path),
    /// 这个位置的内容或属性变了。
    Content(&'a Path),
    /// 系统丢弃过事件，或监听已经失效，需要整体核对。
    Lost,
}

/// 丢弃后停止监听。
pub struct FolderWatch(RecommendedWatcher);

impl FolderWatch {
    /// `on` 在系统的监听线程里调用，应尽快返回。
    pub fn new(on: impl Fn(Seen<'_>) + Send + 'static) -> AppResult<Self> {
        // 查询状态时的读取也会产生访问事件，必须排除，否则刷新会引起下一次刷新。
        let config = Config::default().with_event_kinds(EventKindMask::CORE);
        let handler = move |event: notify::Result<Event>| match event {
            Ok(event) if !event.need_rescan() => {
                let entry = matches!(
                    event.kind,
                    EventKind::Create(_)
                        | EventKind::Remove(_)
                        | EventKind::Modify(ModifyKind::Name(_))
                );
                for path in &event.paths {
                    on(if entry {
                        Seen::Entry(path)
                    } else {
                        Seen::Content(path)
                    });
                }
            }
            _ => on(Seen::Lost),
        };
        RecommendedWatcher::new(handler, config)
            .map(Self)
            .map_err(unavailable)
    }

    pub fn add(&mut self, dir: &Path, depth: Depth) -> AppResult<()> {
        let mode = match depth {
            Depth::Entries => RecursiveMode::NonRecursive,
            Depth::Tree => RecursiveMode::Recursive,
        };
        self.0.watch(dir, mode).map_err(unavailable)
    }

    /// 目录可能已经不在，此时系统早已停止监听。
    pub fn remove(&mut self, dir: &Path) {
        let _ = self.0.unwatch(dir);
    }
}

fn unavailable(error: notify::Error) -> AppError {
    AppError::new(
        ErrorCode::WatchFailed,
        format!("无法监听这个目录的变化，请改用手动刷新。（{error}）"),
    )
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use super::*;

    type Log = mpsc::Receiver<(bool, PathBuf)>;

    fn watch(dir: &Path, depth: Depth) -> (FolderWatch, Log) {
        let (send, log) = mpsc::channel();
        let mut watch = FolderWatch::new(move |seen| {
            let _ = match seen {
                Seen::Entry(path) => send.send((true, path.to_path_buf())),
                Seen::Content(path) => send.send((false, path.to_path_buf())),
                Seen::Lost => Ok(()),
            };
        })
        .unwrap();
        watch.add(dir, depth).unwrap();
        (watch, log)
    }

    fn wait_for(log: &Log, mut expected: impl FnMut(bool, &Path) -> bool) -> bool {
        let deadline = Instant::now() + Duration::from_secs(10);
        while let Ok((entry, path)) = log.recv_timeout(deadline - Instant::now()) {
            if expected(entry, &path) {
                return true;
            }
        }
        false
    }

    #[test]
    fn entries_report_additions_renames_and_removals_of_the_first_level() {
        let temp = tempfile::tempdir().unwrap();
        let dir = std::fs::canonicalize(temp.path()).unwrap();
        std::fs::create_dir_all(dir.join("old/inner")).unwrap();
        let (_watch, log) = watch(&dir, Depth::Entries);

        std::fs::write(dir.join("old/inner/file.txt"), "x").unwrap();
        std::fs::rename(dir.join("old"), dir.join("new")).unwrap();
        assert!(wait_for(&log, |entry, path| entry && path.ends_with("new")));
        std::fs::remove_dir_all(dir.join("new")).unwrap();
        std::fs::create_dir(dir.join("last")).unwrap();
        let mut inner = false;
        assert!(wait_for(&log, |entry, path| {
            inner |= path.ends_with("file.txt");
            entry && path.ends_with("last")
        }));
        assert!(!inner, "第一层以下的变化不应上报");
    }

    #[test]
    fn a_tree_reports_nested_edits_but_not_reads() {
        let temp = tempfile::tempdir().unwrap();
        let dir = std::fs::canonicalize(temp.path()).unwrap();
        std::fs::create_dir_all(dir.join("src/deep")).unwrap();
        std::fs::write(dir.join("src/deep/a.rs"), "a").unwrap();
        let (_watch, log) = watch(&dir, Depth::Tree);

        let quiet = Duration::from_millis(500);
        let read = || {
            std::fs::read(dir.join("src/deep/a.rs")).unwrap();
            std::fs::read_dir(dir.join("src")).unwrap().count();
        };
        // Windows 会把准备文件时的目录时间更新推迟到下一次打开目录，所以先读一遍再等事件过去。
        read();
        while log.recv_timeout(quiet).is_ok() {}
        read();
        assert_eq!(log.recv_timeout(quiet).ok(), None, "读取不应触发变化");
        std::fs::write(dir.join("src/deep/b.rs"), "b").unwrap();
        assert!(wait_for(&log, |entry, path| entry && path.ends_with("b.rs")));
        std::fs::write(dir.join("src/deep/a.rs"), "changed").unwrap();
        assert!(wait_for(&log, |_, path| path.ends_with("a.rs")));
    }
}
