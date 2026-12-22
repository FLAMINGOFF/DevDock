//! 位置键。

use std::path::{Path, PathBuf};

use serde::Serialize;

/// 目录的唯一键，取自操作系统返回的规范路径，保留磁盘上的真实大小写。
///
/// Windows 支持按目录开启大小写敏感，所以这里从不整体转小写。大小写不同的两种写法会由
/// 系统的规范化得到同一个键。
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(transparent)]
pub struct PathKey(String);

impl PathKey {
    /// 用已经规范化的绝对路径建键。请优先使用 `adapters::fs::locate`。
    pub fn from_canonical(path: &Path) -> Option<Self> {
        path.to_str().map(|text| Self(strip_verbatim(text)))
    }

    /// 从数据库读出的键。
    pub fn from_stored(text: String) -> Self {
        Self(text)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn as_path(&self) -> &Path {
        Path::new(&self.0)
    }

    pub fn child(&self, name: &str) -> Self {
        let joined: PathBuf = self.as_path().join(name);
        Self(joined.to_string_lossy().into_owned())
    }

    pub fn parent(&self) -> Option<Self> {
        let parent = self.as_path().parent()?.to_str()?;
        (!parent.is_empty()).then(|| Self(parent.to_owned()))
    }

    pub fn name(&self) -> &str {
        self.as_path()
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(&self.0)
    }

    /// 按路径分量判断包含关系，`/work/app` 不包含 `/work/app-old`。
    pub fn contains(&self, other: &Self) -> bool {
        other.as_path().starts_with(self.as_path())
    }

    /// 相对路径统一用 `/` 分隔，根自身返回空串。
    pub fn relative(&self, other: &Self) -> Option<String> {
        let rest = other.as_path().strip_prefix(self.as_path()).ok()?;
        let parts: Vec<_> = rest.iter().map(|part| part.to_string_lossy()).collect();
        Some(parts.join("/"))
    }

    /// 是否只差大小写。仅用于识别「同一目录改了大小写」，不能当作相等。
    pub fn differs_only_by_case(&self, other: &Self) -> bool {
        self != other && self.to_lowercase() == other.to_lowercase()
    }

    /// 只供宽松比较，结果不能入库。
    pub fn to_lowercase(&self) -> Self {
        Self(self.0.to_lowercase())
    }
}

/// `\\?\C:\x` 还原成 `C:\x`，`\\?\UNC\host\x` 还原成 `\\host\x`，盘符统一大写。
fn strip_verbatim(text: &str) -> String {
    let plain = if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else {
        text.strip_prefix(r"\\?\").unwrap_or(text).to_owned()
    };
    let bytes = plain.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_lowercase() {
        let mut upper = plain;
        upper[..1].make_ascii_uppercase();
        return upper;
    }
    plain
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verbatim_prefixes_are_removed_without_touching_case() {
        assert_eq!(
            strip_verbatim(r"\\?\d:\Work\HarborAPI"),
            r"D:\Work\HarborAPI"
        );
        assert_eq!(strip_verbatim(r"\\?\UNC\nas\共享\App"), r"\\nas\共享\App");
        assert_eq!(strip_verbatim("/home/me/App"), "/home/me/App");
    }

    #[test]
    fn containment_follows_components() {
        let base = std::env::temp_dir().join("work");
        let key = |path: PathBuf| PathKey::from_canonical(&path).unwrap();
        let root = key(base.join("app"));
        assert!(root.contains(&root));
        assert!(root.contains(&key(base.join("app").join("src"))));
        assert!(!root.contains(&key(base.join("app-old"))));
        assert_eq!(
            root.relative(&root.child("文档").child("a b")),
            Some("文档/a b".to_owned())
        );
        assert_eq!(root.child("x").parent(), Some(root));
    }
}
