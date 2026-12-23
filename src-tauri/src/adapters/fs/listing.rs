//! 目录第一层的文件清单，以及有大小上限的纯文本预览。

use std::fs;
use std::io::{self, Read};
use std::path::Path;
use std::time::UNIX_EPOCH;

use serde::Serialize;
use ts_rs::TS;

/// 每个目录最多列出的条目数。超出时标明结果不完整。
pub const MAX_ENTRIES: usize = 500;
pub const MAX_PREVIEW_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum EntryKind {
    File,
    Folder,
    /// 链接只显示名称，不跟随。
    Link,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FolderEntry {
    pub name: String,
    pub kind: EntryKind,
    pub size: u64,
    pub modified_ms: Option<i64>,
    /// 扩展名像文本文件，可以尝试预览。
    pub text: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Listing {
    pub entries: Vec<FolderEntry>,
    pub truncated: bool,
}

impl Listing {
    pub fn files(&self) -> impl Iterator<Item = &FolderEntry> {
        self.entries
            .iter()
            .filter(|entry| entry.kind == EntryKind::File)
    }
}

pub fn first_level(dir: &Path, limit: usize) -> io::Result<Listing> {
    let mut listing = Listing::default();
    for entry in fs::read_dir(dir)? {
        if listing.entries.len() >= limit {
            listing.truncated = true;
            break;
        }
        let entry = entry?;
        let raw = entry.file_name();
        // 无法表示的名称没法再次定位，不列出。
        let Some(name) = raw.to_str() else {
            listing.truncated = true;
            continue;
        };
        let kind = entry.file_type()?;
        let kind = if kind.is_symlink() {
            EntryKind::Link
        } else if kind.is_dir() {
            EntryKind::Folder
        } else {
            EntryKind::File
        };
        let meta = entry.metadata().ok();
        listing.entries.push(FolderEntry {
            text: kind == EntryKind::File && looks_like_text(name),
            size: match (&meta, kind) {
                (Some(meta), EntryKind::File) => meta.len(),
                _ => 0,
            },
            modified_ms: meta
                .and_then(|meta| meta.modified().ok())
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map(|elapsed| elapsed.as_millis() as i64),
            name: name.to_owned(),
            kind,
        });
    }
    listing
        .entries
        .sort_by_cached_key(|entry| (entry.name.to_lowercase(), entry.name.clone()));
    Ok(listing)
}

fn looks_like_text(name: &str) -> bool {
    let Some((stem, extension)) = name.rsplit_once('.') else {
        return matches!(name, "README" | "LICENSE" | "CHANGELOG" | "Makefile");
    };
    stem.is_empty()
        || matches!(
            extension.to_ascii_lowercase().as_str(),
            "txt"
                | "md"
                | "markdown"
                | "log"
                | "csv"
                | "tsv"
                | "json"
                | "jsonl"
                | "yaml"
                | "yml"
                | "toml"
                | "ini"
                | "cfg"
                | "conf"
                | "xml"
                | "html"
                | "htm"
                | "css"
                | "js"
                | "cjs"
                | "mjs"
                | "jsx"
                | "ts"
                | "tsx"
                | "rs"
                | "go"
                | "py"
                | "java"
                | "kt"
                | "cs"
                | "c"
                | "h"
                | "cpp"
                | "hpp"
                | "sql"
                | "sh"
                | "ps1"
                | "bat"
                | "cmd"
                | "diff"
                | "patch"
        )
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TextPreview {
    pub text: String,
    pub size: u64,
    /// 文件超过上限，只读取了开头。
    pub truncated: bool,
    pub encoding: &'static str,
}

/// 读取文本文件开头。内容不是文本时返回空。
pub fn read_text(file: &Path, limit: usize) -> io::Result<Option<TextPreview>> {
    let file = fs::File::open(file)?;
    let size = file.metadata()?.len();
    let mut bytes = Vec::new();
    file.take(limit as u64).read_to_end(&mut bytes)?;
    let truncated = size > bytes.len() as u64;
    Ok(
        decode(&bytes, truncated).map(|(text, encoding)| TextPreview {
            text,
            size,
            truncated,
            encoding,
        }),
    )
}

/// 依次尝试 BOM、UTF-8 和 GB18030。中文 Windows 上的旧工具仍常写出后者。
fn decode(bytes: &[u8], truncated: bool) -> Option<(String, &'static str)> {
    if let Some((encoding, _)) = encoding_rs::Encoding::for_bom(bytes) {
        let (text, _, _) = encoding.decode(bytes);
        return Some((text.into_owned(), encoding.name()));
    }
    if bytes.contains(&0) {
        return None;
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => return Some((text.to_owned(), "UTF-8")),
        // 截断可能正好切开最后一个字符。
        Err(error) if truncated && error.error_len().is_none() => {
            let text = String::from_utf8_lossy(&bytes[..error.valid_up_to()]);
            return Some((text.into_owned(), "UTF-8"));
        }
        Err(_) => {}
    }
    let (text, _, _) = encoding_rs::GB18030.decode(bytes);
    Some((text.into_owned(), "GB18030"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_decoded_without_guessing_binary() {
        let decode = |bytes: &[u8]| decode(bytes, false);
        assert_eq!(
            decode("验收通过".as_bytes()),
            Some(("验收通过".into(), "UTF-8"))
        );
        assert_eq!(
            decode(&[0xD1, 0xE9, 0xCA, 0xD5]),
            Some(("验收".into(), "GB18030"))
        );
        assert_eq!(
            decode(&[0xFF, 0xFE, 0x8C, 0x9A]),
            Some(("验".into(), "UTF-16LE"))
        );
        assert_eq!(decode(b"PK\x03\x04\0\0"), None);
    }

    #[test]
    fn previews_stop_at_the_limit_without_breaking_a_character() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("长.txt");
        fs::write(&file, "验收".repeat(100)).unwrap();
        let preview = read_text(&file, 10).unwrap().unwrap();
        assert_eq!(preview.text, "验收验");
        assert!(preview.truncated);
        assert_eq!(preview.size, 600);
    }

    #[test]
    fn listings_are_bounded_and_do_not_follow_links() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["b.zip", "A.md", "c.txt"] {
            fs::write(dir.path().join(name), "x").unwrap();
        }
        fs::create_dir(dir.path().join("子目录")).unwrap();
        let listing = first_level(dir.path(), 10).unwrap();
        let names: Vec<_> = listing.entries.iter().map(|item| &item.name[..]).collect();
        assert_eq!(names, ["A.md", "b.zip", "c.txt", "子目录"]);
        assert_eq!(listing.files().count(), 3);
        assert!(listing.entries[0].text && !listing.entries[1].text);
        assert!(!listing.truncated);
        assert!(first_level(dir.path(), 2).unwrap().truncated);
    }
}
