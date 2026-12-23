//! 预览内容的指纹。

use std::hash::{DefaultHasher, Hash, Hasher};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// 一份预览内容的指纹。用户确认时原样传回，和那一刻的内容比较，不同就要重新核对。
///
/// 只在同一次运行里可以比较，不写入数据文件。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(transparent)]
pub struct Fingerprint(String);

impl Fingerprint {
    pub fn of(content: &impl Hash) -> Self {
        let mut hasher = DefaultHasher::new();
        content.hash(&mut hasher);
        // 界面的数字只精确到 53 位，所以用文字传递。
        Self(format!("{:016x}", hasher.finish()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_content_always_gives_the_same_text() {
        let first = Fingerprint::of(&("书签", 1));
        assert_eq!(first, Fingerprint::of(&("书签", 1)));
        assert_ne!(first, Fingerprint::of(&("书签", 2)));
        let sent = serde_json::to_string(&first).unwrap();
        assert_eq!(serde_json::from_str::<Fingerprint>(&sent).unwrap(), first);
    }
}
