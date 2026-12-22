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

    /// 登记的键和系统刚返回的键是不是同一个位置。Windows 与 macOS 上，用户可能只改了大小写。
    pub fn same_place(&self, actual: &Self) -> bool {
        self == actual
            || (cfg!(any(windows, target_os = "macos")) && self.differs_only_by_case(actual))
    }

    /// 是否只差大小写。仅用于识别「同一目录改了大小写」，不能当作相等。
    fn differs_only_by_case(&self, other: &Self) -> bool {
        self != other && self.to_lowercase() == other.to_lowercase()
    }

    /// 从头开始有多少级写法完全相同。
    pub fn shared_levels(&self, other: &Self) -> usize {
        let levels = self
            .as_path()
            .components()
            .zip(other.as_path().components());
        levels.take_while(|(one, two)| one == two).count()
    }

    /// `old` 改了大小写，现在写作 `new`。返回本键现在的写法：和 `old` 共有的各级随之改变，其余
    /// 不变。
    pub fn recased(&self, old: &Self, new: &Self) -> Self {
        let shared = self.shared_levels(old);
        let renamed = new.as_path().components().take(shared);
        let path: PathBuf = renamed
            .chain(self.as_path().components().skip(shared))
            .collect();
        Self(path.to_string_lossy().into_owned())
    }

    /// 本键原来是 `old`，当时显示为 `shown`。返回现在的显示写法。
    ///
    /// 显示的路径可能经过链接，开头和键不同，所以从末尾起逐级对照，只改和 `old` 相同的部分。
    pub fn shown_like(&self, shown: &str, old: &Self) -> String {
        let mut parts: Vec<_> = Path::new(shown).components().collect();
        let levels = old.as_path().components().rev();
        let levels = levels.zip(self.as_path().components().rev());
        for (part, (old, new)) in parts.iter_mut().rev().zip(levels) {
            if *part != old {
                break;
            }
            *part = new;
        }
        let path: PathBuf = parts.iter().collect();
        path.to_string_lossy().into_owned()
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

    #[test]
    fn a_change_of_case_reaches_parents_siblings_and_contents() {
        let base = PathKey::from_canonical(&std::env::temp_dir()).unwrap();
        let (old, new) = (
            base.child("Work").child("App"),
            base.child("work").child("app"),
        );
        assert!(old.differs_only_by_case(&new));
        for (before, after) in [
            (old.clone(), new.clone()),
            (old.child(".git"), new.child(".git")),
            (base.child("Work"), base.child("work")),
            (
                base.child("Work").child("App-b"),
                base.child("work").child("App-b"),
            ),
            // 同时存在的另一个目录，只有上级改了写法。
            (
                base.child("Work").child("APP"),
                base.child("work").child("APP"),
            ),
            (base.child("Works"), base.child("Works")),
        ] {
            assert_eq!(before.recased(&old, &new), after);
        }
        // 经过链接选中的工作区，显示的开头和真实位置不同。
        let link = base.child("link");
        assert_eq!(
            new.shown_like(link.child("App").as_str(), &old),
            link.child("app").as_str()
        );
        assert_eq!(new.shown_like(old.as_str(), &old), new.as_str());
    }
}
