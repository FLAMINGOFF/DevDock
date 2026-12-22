//! 解析 Git 的机器可读输出。全部使用 `-z`，路径中的空格、中文和换行都不需要转义。

use std::collections::HashMap;
use std::path::PathBuf;

use super::{
    ChangeKind, CommitInfo, FileChange, GitError, GitResult, GitVersion, LineCount, ListedWorktree,
    StatusEntry, WorktreeStatus,
};
use crate::domain::oid::{ObjectKind, Oid};

pub fn version(output: &[u8]) -> GitResult<GitVersion> {
    let text = String::from_utf8_lossy(output);
    let mut parts = text
        .trim()
        .strip_prefix("git version ")
        .ok_or(GitError::Unexpected("版本号"))?
        .split(|c: char| !c.is_ascii_digit())
        .map(|part| part.parse().ok());
    let mut next = || parts.next().flatten();
    Ok(GitVersion {
        major: next().ok_or(GitError::Unexpected("版本号"))?,
        minor: next().ok_or(GitError::Unexpected("版本号"))?,
        patch: next().unwrap_or(0),
    })
}

/// 记录之间以空字段分隔。未知字段一律忽略，方便兼容更新的 Git。
pub fn worktrees(output: &[u8]) -> GitResult<Vec<ListedWorktree>> {
    let mut found = Vec::new();
    let mut current: Option<ListedWorktree> = None;
    for field in output.split(|byte| *byte == 0) {
        if field.is_empty() {
            found.extend(current.take());
            continue;
        }
        let text = String::from_utf8_lossy(field);
        let (name, value) = text.split_once(' ').unwrap_or((&text, ""));
        if name == "worktree" {
            found.extend(current.replace(ListedWorktree {
                path: native_path(value),
                ..Default::default()
            }));
            continue;
        }
        let entry = current.as_mut().ok_or(GitError::Unexpected("工作树列表"))?;
        match name {
            "bare" => entry.bare = true,
            "HEAD" => entry.head = Oid::parse(value),
            "branch" => entry.branch = Some(short_branch(value)),
            "locked" => entry.locked = Some(value.to_owned()),
            "prunable" => entry.prunable = Some(value.to_owned()),
            _ => {}
        }
    }
    found.extend(current);
    Ok(found)
}

fn short_branch(reference: &str) -> String {
    reference
        .strip_prefix("refs/heads/")
        .unwrap_or(reference)
        .to_owned()
}

/// Git 在 Windows 上输出 `C:/a/b`，统一换成系统分隔符。
pub fn native_path(text: &str) -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(text.replace('/', "\\"))
    } else {
        PathBuf::from(text)
    }
}

/// 每个路径只留一条。`git rm --cached` 之后仍在磁盘上的文件，Git 会先后列为暂存的删除和未跟踪，
/// 这里合成一条，同时保留两种状态。
pub fn status(output: &[u8]) -> GitResult<WorktreeStatus> {
    const BAD: GitError = GitError::Unexpected("工作树状态");
    let mut result = WorktreeStatus::default();
    // 按原始字节比较，不受无法显示的字符影响。未跟踪的总是列在最后。
    let mut removed: HashMap<&[u8], usize> = HashMap::new();
    let mut fields = output.split(|byte| *byte == 0);
    while let Some(field) = fields.next() {
        if field.is_empty() {
            continue;
        }
        let text = String::from_utf8_lossy(field);
        let (kind, rest) = text.split_once(' ').ok_or(BAD)?;
        match kind {
            "#" => match rest.split_once(' ') {
                Some(("branch.oid", value)) => result.head = Oid::parse(value),
                Some(("branch.head", value)) if value != "(detached)" => {
                    result.branch = Some(value.to_owned());
                }
                _ => {}
            },
            // 1 XY sub mH mI mW hH hI path
            "1" => {
                let path = rest.splitn(8, ' ').nth(7).ok_or(BAD)?;
                let entry = tracked(rest, path, None)?;
                if entry.staged == Some(ChangeKind::Deleted) {
                    let raw = field.splitn(9, |byte| *byte == b' ').nth(8).ok_or(BAD)?;
                    removed.insert(raw, result.files.len());
                }
                result.files.push(entry);
            }
            // 2 XY sub mH mI mW hH hI Xscore path NUL origPath
            "2" => {
                let path = rest.splitn(9, ' ').nth(8).ok_or(BAD)?;
                let old = fields.next().ok_or(BAD)?;
                let old = String::from_utf8_lossy(old).into_owned();
                result.files.push(tracked(rest, path, Some(old))?);
            }
            // u XY sub m1 m2 m3 mW h1 h2 h3 path
            "u" => {
                let path = rest.splitn(10, ' ').nth(9).ok_or(BAD)?;
                result.files.push(StatusEntry {
                    conflicted: true,
                    ..blank(path)
                });
            }
            "?" => match removed.get(&field[2..]) {
                Some(&index) => result.files[index].untracked = true,
                None => result.files.push(StatusEntry {
                    untracked: true,
                    ..blank(rest)
                }),
            },
            _ => {}
        }
    }
    Ok(result)
}

fn blank(path: &str) -> StatusEntry {
    StatusEntry {
        path: path.to_owned(),
        old_path: None,
        staged: None,
        unstaged: None,
        untracked: false,
        conflicted: false,
    }
}

fn tracked(rest: &str, path: &str, old_path: Option<String>) -> GitResult<StatusEntry> {
    let mut codes = rest.chars();
    let (Some(x), Some(y)) = (codes.next(), codes.next()) else {
        return Err(GitError::Unexpected("工作树状态"));
    };
    Ok(StatusEntry {
        old_path,
        staged: change_kind(x),
        unstaged: change_kind(y),
        ..blank(path)
    })
}

fn change_kind(code: char) -> Option<ChangeKind> {
    Some(match code {
        'M' => ChangeKind::Modified,
        'T' => ChangeKind::TypeChanged,
        'A' => ChangeKind::Added,
        'D' => ChangeKind::Deleted,
        'R' => ChangeKind::Renamed,
        'C' => ChangeKind::Copied,
        _ => return None,
    })
}

/// 普通文件为 `新增 TAB 删除 TAB 路径 NUL`，重命名为 `新增 TAB 删除 TAB NUL 旧 NUL 新 NUL`，
/// 二进制文件的行数写作 `-`。
pub fn numstat(output: &[u8]) -> GitResult<Vec<FileChange>> {
    const BAD: GitError = GitError::Unexpected("差异统计");
    let mut changes = Vec::new();
    let mut fields = output.split(|byte| *byte == 0);
    while let Some(field) = fields.next() {
        if field.is_empty() {
            continue;
        }
        let text = String::from_utf8_lossy(field);
        let mut parts = text.splitn(3, '\t');
        let (Some(added), Some(deleted), Some(path)) = (parts.next(), parts.next(), parts.next())
        else {
            return Err(BAD);
        };
        let lines = match (added, deleted) {
            ("-", "-") => None,
            _ => Some(LineCount {
                added: added.parse().map_err(|_| BAD)?,
                deleted: deleted.parse().map_err(|_| BAD)?,
            }),
        };
        let mut next = || {
            let bytes = fields.next().filter(|bytes| !bytes.is_empty()).ok_or(BAD)?;
            Ok::<_, GitError>(String::from_utf8_lossy(bytes).into_owned())
        };
        let (old_path, path) = if path.is_empty() {
            (Some(next()?), next()?)
        } else {
            (None, path.to_owned())
        };
        changes.push(FileChange {
            path,
            old_path,
            lines,
        });
    }
    Ok(changes)
}

/// 与 `cli::LOG_FORMAT` 对应，每个提交四个字段。
pub fn commits(output: &[u8]) -> GitResult<Vec<CommitInfo>> {
    const BAD: GitError = GitError::Unexpected("提交记录");
    if output.is_empty() {
        return Ok(Vec::new());
    }
    // 每条记录都以 NUL 结尾，去掉最后一个再切分，才能发现残缺的记录。
    let body = output.strip_suffix(&[0]).ok_or(BAD)?;
    let fields: Vec<_> = body.split(|byte| *byte == 0).collect();
    fields
        .chunks(4)
        .map(|chunk| {
            if chunk.len() != 4 {
                return Err(BAD);
            }
            let text = |index: usize| String::from_utf8_lossy(chunk[index]);
            let seconds: i64 = text(2).parse().map_err(|_| BAD)?;
            Ok(CommitInfo {
                oid: Oid::parse(&text(0)).ok_or(BAD)?,
                short: text(1).into_owned(),
                committed_ms: seconds.saturating_mul(1000),
                subject: text(3).into_owned(),
            })
        })
        .collect()
}

pub fn objects(output: &[u8]) -> GitResult<Vec<(Oid, ObjectKind)>> {
    const BAD: GitError = GitError::Unexpected("对象列表");
    String::from_utf8_lossy(output)
        .lines()
        .map(|line| {
            let (oid, kind) = line.split_once(' ').ok_or(BAD)?;
            let kind = match kind {
                "commit" => ObjectKind::Commit,
                _ => ObjectKind::Other,
            };
            Ok((Oid::parse(oid).ok_or(BAD)?, kind))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "607e1281c593efd72848e188abb89f9cde718a26";
    const B: &str = "8fc9d4a239a563cf62ad3ea9cbcc7437defd8bd6";

    fn nul(text: &str) -> Vec<u8> {
        text.replace('|', "\0").into_bytes()
    }

    #[test]
    fn versions_with_vendor_suffixes() {
        let found = version(b"git version 2.47.1.windows.2\n").unwrap();
        assert_eq!((found.major, found.minor, found.patch), (2, 47, 1));
        assert_eq!(version(b"git version 2.50\n").unwrap().patch, 0);
        assert!(version(b"usage: git").is_err());
    }

    #[test]
    fn worktree_records_keep_flags_and_ignore_unknown_fields() {
        let output = nul(&format!(
            "worktree /w/主 目录|HEAD {A}|branch refs/heads/feat/x||\
             worktree /w/b|HEAD {B}|detached|locked usb disk|future field||\
             worktree /w/new|HEAD {zero}|branch refs/heads/main|prunable gone||\
             worktree /w/bare|bare||",
            zero = "0".repeat(40),
        ));
        let found = worktrees(&output).unwrap();
        assert_eq!(found.len(), 4);
        assert_eq!(found[0].path, native_path("/w/主 目录"));
        assert_eq!(found[0].branch.as_deref(), Some("feat/x"));
        assert_eq!(found[1].branch, None);
        assert_eq!(found[1].locked.as_deref(), Some("usb disk"));
        assert_eq!(found[2].head, None, "全零编号代表尚无提交");
        assert_eq!(found[2].prunable.as_deref(), Some("gone"));
        assert!(found[3].bare);
    }

    #[test]
    fn status_separates_staged_unstaged_and_renames() {
        let output = nul(&format!(
            "# branch.oid {A}|# branch.head main|# branch.future 1|\
             1 MM N... 100644 100644 100644 {A} {A} 含 空格.txt|\
             2 R. N... 100644 100644 100644 {A} {A} R100 新.txt|旧 名.txt|\
             u UU N... 100644 100644 100644 100644 {A} {A} {A} 冲突.txt|\
             ? 新目录/一.txt|? 别的仓库/|"
        ));
        let found = status(&output).unwrap();
        assert_eq!(found.head, Oid::parse(A));
        assert_eq!(found.branch.as_deref(), Some("main"));
        let [both, renamed, conflict, untracked, folder] = found.files.as_slice() else {
            panic!("{:?}", found.files);
        };
        assert_eq!(both.path, "含 空格.txt");
        assert_eq!(both.staged, Some(ChangeKind::Modified));
        assert_eq!(both.unstaged, Some(ChangeKind::Modified));
        assert_eq!(renamed.path, "新.txt");
        assert_eq!(renamed.old_path.as_deref(), Some("旧 名.txt"));
        assert_eq!(renamed.unstaged, None);
        assert!(conflict.conflicted && conflict.path == "冲突.txt");
        assert!(untracked.untracked && untracked.path == "新目录/一.txt");
        assert!(!untracked.is_folder());
        assert!(folder.untracked && folder.is_folder());
    }

    #[test]
    fn a_file_dropped_from_the_index_but_kept_on_disk_is_one_path() {
        // 文件名里的空格不影响对照，含非法字节的名称也不会互相混淆。
        let line = |code: &str, name: &[u8]| {
            let mut line = format!("1 {code} N... 100644 000000 000000 {A} {A} ").into_bytes();
            line.extend(name);
            line.push(0);
            line
        };
        let mut output = line("D.", b"kept file.txt");
        output.extend(line("D.", b"gone.txt"));
        output.extend(line("D.", b"bad\xff"));
        output.extend(b"? bad\xfe\0? kept file.txt\0");
        let found = status(&output).unwrap();
        let states: Vec<_> = found
            .files
            .iter()
            .map(|file| (file.path.as_str(), file.staged.is_some(), file.untracked))
            .collect();
        assert_eq!(
            states,
            [
                ("kept file.txt", true, true),
                ("gone.txt", true, false),
                ("bad\u{fffd}", true, false),
                ("bad\u{fffd}", false, true),
            ]
        );
    }

    #[test]
    fn status_of_empty_and_detached_repositories() {
        let empty = status(&nul("# branch.oid (initial)|# branch.head main|")).unwrap();
        assert_eq!((empty.head, empty.branch.as_deref()), (None, Some("main")));
        let detached =
            status(&nul(&format!("# branch.oid {A}|# branch.head (detached)|"))).unwrap();
        assert_eq!((detached.head, detached.branch), (Oid::parse(A), None));
    }

    #[test]
    fn numstat_handles_binary_and_renames() {
        let output = nul("-\t-\tb.bin|1\t0\ta\tb.txt|3\t2\t|旧.txt|新.txt|");
        let found = numstat(&output).unwrap();
        assert_eq!(found[0].lines, None);
        assert_eq!(found[1].path, "a\tb.txt");
        assert_eq!(found[2].old_path.as_deref(), Some("旧.txt"));
        assert_eq!(found[2].path, "新.txt");
        assert_eq!(
            found[2].lines,
            Some(LineCount {
                added: 3,
                deleted: 2
            })
        );
        assert!(numstat(&nul("3\t2\t|旧.txt|")).is_err());
    }

    #[test]
    fn commit_records_allow_empty_subjects() {
        let found = commits(&nul(&format!(
            "{A}|607e128|1700000000|二 / x|{B}|8fc9d4a|1||"
        )))
        .unwrap();
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].committed_ms, 1_700_000_000_000);
        assert_eq!(found[1].subject, "");
        assert!(commits(b"").unwrap().is_empty());
        assert!(commits(&nul(&format!("{A}|607e128|"))).is_err());
    }
}
