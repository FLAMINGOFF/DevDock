//! Git 对象编号。短号只用于输入和显示，入库的一律是完整编号。

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// 完整对象编号，40 位（SHA-1）或 64 位（SHA-256）小写十六进制。
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(try_from = "String", into = "String")]
#[ts(type = "string")]
pub struct Oid(String);

impl Oid {
    /// 全零编号是 Git 表示「没有提交」的占位值，不是对象，一并拒绝。
    pub fn parse(text: &str) -> Option<Self> {
        let valid = matches!(text.len(), 40 | 64)
            && text
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            && text.bytes().any(|b| b != b'0');
        valid.then(|| Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// 只用于没有 Git 可问时的显示。能查询时以 Git 给出的唯一缩写为准。
    pub fn short(&self) -> &str {
        &self.0[..7]
    }
}

impl std::fmt::Display for Oid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl TryFrom<String> for Oid {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::parse(&value).ok_or("不是完整的提交编号")
    }
}

impl From<Oid> for String {
    fn from(value: Oid) -> Self {
        value.0
    }
}

/// 用户输入或目录名中的编号前缀。Git 要求至少 4 位。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct HexPrefix(String);

impl HexPrefix {
    pub fn parse(text: &str) -> Option<Self> {
        let valid = (4..=64).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_hexdigit());
        valid.then(|| Self(text.to_ascii_lowercase()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObjectKind {
    Commit,
    Other,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_ids_must_be_complete_lowercase_and_real() {
        assert!(Oid::parse(&"a1".repeat(20)).is_some());
        assert!(Oid::parse(&"a1".repeat(32)).is_some());
        for bad in [
            "",
            "abc1234",
            &"A1".repeat(20),
            &"g1".repeat(20),
            &"0".repeat(40),
        ] {
            assert!(Oid::parse(bad).is_none(), "{bad}");
        }
        assert!(serde_json::from_str::<Oid>("\"abc1234\"").is_err());
    }

    #[test]
    fn prefixes_are_normalised_and_reject_options() {
        assert_eq!(HexPrefix::parse("F8A31D2").unwrap().as_str(), "f8a31d2");
        for bad in ["", "abc", "--all", "HEAD", "f8a31d2^", "f8a3 1d2"] {
            assert!(HexPrefix::parse(bad).is_none(), "{bad}");
        }
    }
}
