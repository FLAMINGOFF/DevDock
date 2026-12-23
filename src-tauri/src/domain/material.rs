//! 资料目录与提交的关联规则。
//!
//! 目录名只是弱证据。这里只产生候选，确认永远来自用户。

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::oid::{HexPrefix, ObjectKind, Oid};

/// 目录名里常见的短号长度从 7 位起。更短的片段误报太多，不当作线索。
const MIN_HINT_LEN: usize = 7;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
pub enum LinkState {
    Candidate,
    Confirmed,
    Ignored,
}

impl LinkState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Candidate => "candidate",
            Self::Confirmed => "confirmed",
            Self::Ignored => "ignored",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "candidate" => Some(Self::Candidate),
            "confirmed" => Some(Self::Confirmed),
            "ignored" => Some(Self::Ignored),
            _ => None,
        }
    }
}

/// 从目录名得到的线索。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameEvidence {
    /// 项目名与短号之间的文字，例如 `review6`。
    pub label: Option<String>,
    /// 标签里的轮次，例如 `review6` 得到 6。没有写就不猜。
    pub round: Option<u32>,
    pub hint: RevHint,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RevHint {
    One {
        /// 目录名中的原文，入库和展示都用它。
        text: String,
        prefix: HexPrefix,
        /// 纯数字或纯字母的片段可能是日期、编号或单词，只有真能解析到提交时才采信。
        weak: bool,
    },
    /// 名称里有多个短号，例如两个版本的差异说明。由用户指定，不自动选。
    Many(Vec<String>),
}

impl RevHint {
    pub fn text(&self) -> String {
        match self {
            Self::One { text, .. } => text.clone(),
            Self::Many(texts) => texts.join(" "),
        }
    }
}

/// 按项目名边界精确匹配目录名，再提取标签、轮次和短号。
///
/// `HarborAPI-review6-f8a31d2` 属于 `HarborAPI`，但 `HarborAPI2-review-f8a31d2` 不属于。
pub fn parse_folder_name(project: &str, folder: &str) -> Option<NameEvidence> {
    let rest = strip_project(project, folder)?;
    let mut hints: Vec<HintToken> = ascii_tokens(rest)
        .filter_map(|(start, token)| hint_in_token(start, token))
        .collect();
    if hints.iter().any(|hint| !hint.weak) {
        hints.retain(|hint| !hint.weak);
    }
    let label = trim_separators(&rest[..hints.first()?.start]);
    let hint = match hints.as_slice() {
        [only] => RevHint::One {
            text: only.text.to_owned(),
            prefix: only.prefix.clone(),
            weak: only.weak,
        },
        many => RevHint::Many(many.iter().map(|hint| hint.text.to_owned()).collect()),
    };
    Some(NameEvidence {
        round: label.and_then(round_in_label),
        label: label.map(str::to_owned),
        hint,
    })
}

fn strip_project<'a>(project: &str, folder: &'a str) -> Option<&'a str> {
    let rest = folder.strip_prefix(project)?;
    let next = rest.chars().next()?;
    let last = project.chars().next_back()?;
    // 英文名后紧跟中文也算边界，例如「HarborAPI验收-f8a31d2」。
    let boundary = !next.is_alphanumeric() || (last.is_ascii() && !next.is_ascii());
    boundary.then_some(rest)
}

fn ascii_tokens(text: &str) -> impl Iterator<Item = (usize, &str)> {
    // 分隔符可能是多字节字符，用指针差求片段的真实偏移。
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(|token| (token.as_ptr() as usize - text.as_ptr() as usize, token))
}

struct HintToken<'a> {
    start: usize,
    text: &'a str,
    prefix: HexPrefix,
    weak: bool,
}

/// 兼容 `git describe` 的写法，例如 `v1.2.0-4-gf8a31d2`。
fn hint_in_token(start: usize, token: &str) -> Option<HintToken<'_>> {
    let text = token.strip_prefix('g').unwrap_or(token);
    if text.len() < MIN_HINT_LEN {
        return None;
    }
    let prefix = HexPrefix::parse(text)?;
    let digits = text.bytes().filter(u8::is_ascii_digit).count();
    Some(HintToken {
        start,
        text,
        prefix,
        weak: digits == 0 || digits == text.len(),
    })
}

fn trim_separators(text: &str) -> Option<&str> {
    let trimmed = text.trim_matches(|c: char| !c.is_alphanumeric());
    (!trimmed.is_empty()).then_some(trimmed)
}

/// 识别 `review6`、`review-6`、`第6轮`。`v2` 是版本号，`1.2.0-4` 不是轮次，都不算。
fn round_in_label(label: &str) -> Option<u32> {
    let numbered = label
        .strip_prefix('第')
        .and_then(|text| text.strip_suffix('轮'));
    if let Some(number) = numbered {
        return number.trim().parse().ok();
    }
    let word = label.trim_end_matches(|c: char| c.is_ascii_digit());
    let number = &label[word.len()..];
    let word = word.trim_end_matches(['-', '_', ' ']);
    let is_word = !word.is_empty() && word.chars().all(char::is_alphabetic);
    if !is_word || word.eq_ignore_ascii_case("v") || number.len() > 3 {
        return None;
    }
    number.parse().ok()
}

/// 从资料目录的文件名里找一个适合当标题的报告。只有明确写着「报告」的文件，或者唯一的一份
/// 文档才算，其余情况由界面显示目录名。
pub fn report_title<'a>(files: impl Iterator<Item = &'a str>) -> Option<String> {
    let documents: Vec<&str> = files
        .filter_map(|name| {
            let (stem, extension) = name.rsplit_once('.')?;
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "md" | "markdown" | "docx" | "doc" | "pdf" | "html" | "htm"
            )
            .then_some(stem)
        })
        .collect();
    let named = documents
        .iter()
        .find(|stem| stem.contains("报告") || stem.to_lowercase().contains("report"));
    match (named, documents.as_slice()) {
        (Some(stem), _) | (None, [stem]) => Some((*stem).to_owned()),
        _ => None,
    }
}

/// 在一个仓库里解析短号的结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Resolution {
    /// 本地唯一，且对象类型是提交。
    Commit { oid: Oid },
    /// 本地没有这个前缀的对象。
    Missing,
    /// 有多个对象共用这个前缀。`commits` 供用户选择，不自动选第一个。
    Ambiguous { commits: Vec<Oid>, objects: usize },
    /// 唯一，但不是提交。
    NotCommit,
    /// 目录名里写了多个短号。
    SeveralHints,
}

impl Resolution {
    /// `objects` 是本地以该前缀开头的全部对象。只有唯一且为提交时才算解析成功。
    pub fn from_objects(objects: &[(Oid, ObjectKind)]) -> Self {
        match objects {
            [] => Self::Missing,
            [(oid, ObjectKind::Commit)] => Self::Commit { oid: oid.clone() },
            [_] => Self::NotCommit,
            many => Self::Ambiguous {
                commits: many
                    .iter()
                    .filter(|(_, kind)| *kind == ObjectKind::Commit)
                    .map(|(oid, _)| oid.clone())
                    .collect(),
                objects: many.len(),
            },
        }
    }

    pub fn commit(&self) -> Option<&Oid> {
        match self {
            Self::Commit { oid } => Some(oid),
            _ => None,
        }
    }

    /// 可供用户选择的提交。唯一解析时就是它本身。
    pub fn candidates(&self) -> Vec<Oid> {
        match self {
            Self::Commit { oid } => vec![oid.clone()],
            Self::Ambiguous { commits, .. } => commits.clone(),
            _ => Vec::new(),
        }
    }
}

/// 候选证据，扫描器写库的最小单位。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Evidence {
    pub hint: String,
    pub resolution: Resolution,
}

/// 根据线索和解析结果决定是否成为候选。弱线索只有解析成功才算。
pub fn as_candidate(hint: &RevHint, resolution: Resolution) -> Option<Evidence> {
    if matches!(hint, RevHint::One { weak: true, .. }) && resolution.commit().is_none() {
        return None;
    }
    Some(Evidence {
        hint: hint.text(),
        resolution,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(project: &str, folder: &str) -> (Option<String>, Option<u32>, String, bool) {
        let found = parse_folder_name(project, folder).unwrap_or_else(|| panic!("{folder}"));
        match found.hint {
            RevHint::One { text, weak, .. } => (found.label, found.round, text, weak),
            RevHint::Many(texts) => panic!("{folder}: {texts:?}"),
        }
    }

    #[test]
    fn label_round_and_hint_are_extracted() {
        let cases = [
            (
                "HarborAPI-review6-f8a31d2",
                Some("review6"),
                Some(6),
                "f8a31d2",
            ),
            ("HarborAPI-review-f8a31d2", Some("review"), None, "f8a31d2"),
            ("HarborAPI_f8a31d2", None, None, "f8a31d2"),
            ("HarborAPI-第6轮-F8A31D2", Some("第6轮"), Some(6), "F8A31D2"),
            (
                "HarborAPI验收 12 (f8a31d2)",
                Some("验收 12"),
                Some(12),
                "f8a31d2",
            ),
            ("HarborAPI-v2-f8a31d2", Some("v2"), None, "f8a31d2"),
            (
                "HarborAPI-v1.2.0-4-gf8a31d2",
                Some("v1.2.0-4"),
                None,
                "f8a31d2",
            ),
        ];
        for (folder, label, round, hint) in cases {
            assert_eq!(
                one("HarborAPI", folder),
                (label.map(str::to_owned), round, hint.to_owned(), false),
                "{folder}"
            );
        }
    }

    #[test]
    fn project_name_needs_a_boundary() {
        for folder in [
            "HarborAPI",
            "HarborAPI2-review-f8a31d2",
            "HarborAPIs-f8a31d2",
            "harborapi-review-f8a31d2",
            "OldHarborAPI-f8a31d2",
            "HarborAPI-notes",
            "HarborAPI-f8a31d",
        ] {
            assert!(parse_folder_name("HarborAPI", folder).is_none(), "{folder}");
        }
        // 中文名之间没有天然边界，不猜。
        assert!(parse_folder_name("港口", "港口验收-f8a31d2").is_none());
        assert!(parse_folder_name("港口", "港口-验收-f8a31d2").is_some());
    }

    #[test]
    fn dates_and_words_are_weak() {
        assert!(one("App", "App-backup-20261222").3);
        assert!(one("App", "App-defaced").3);
        assert!(
            !one("App", "App-20261222-f8a31d2").3,
            "有强线索时忽略弱线索"
        );

        let hint = parse_folder_name("App", "App-backup-20261222")
            .unwrap()
            .hint;
        assert_eq!(as_candidate(&hint, Resolution::Missing), None);
        let oid = Oid::parse(&"20261222ab".repeat(4)).unwrap();
        assert!(as_candidate(&hint, Resolution::Commit { oid }).is_some());
    }

    #[test]
    fn a_shared_prefix_is_never_resolved_automatically() {
        let oid = |byte: &str| Oid::parse(&byte.repeat(20)).unwrap();
        let commit = (oid("a1"), ObjectKind::Commit);
        let blob = (oid("a2"), ObjectKind::Other);
        assert_eq!(Resolution::from_objects(&[]), Resolution::Missing);
        assert_eq!(
            Resolution::from_objects(std::slice::from_ref(&blob)),
            Resolution::NotCommit
        );
        assert_eq!(
            Resolution::from_objects(std::slice::from_ref(&commit)).commit(),
            Some(&commit.0)
        );
        // 即便其中只有一个提交，也交给用户选。
        assert_eq!(
            Resolution::from_objects(&[commit.clone(), blob]),
            Resolution::Ambiguous {
                commits: vec![commit.0],
                objects: 2
            }
        );
    }

    #[test]
    fn titles_come_from_an_obvious_report_only() {
        let title = |names: &[&str]| report_title(names.iter().copied());
        assert_eq!(
            title(&["results.txt", "验收步骤.md", "第六轮验收报告.md"]).as_deref(),
            Some("第六轮验收报告")
        );
        assert_eq!(title(&["Report-v2.PDF"]).as_deref(), Some("Report-v2"));
        assert_eq!(title(&["说明.md", "a.zip"]).as_deref(), Some("说明"));
        assert_eq!(title(&["a.md", "b.md"]), None);
        assert_eq!(title(&["results.txt"]), None);
    }

    #[test]
    fn several_hints_are_kept_for_the_user() {
        let found = parse_folder_name("App", "App-diff-c635e2b-f8a31d2").unwrap();
        assert_eq!(found.label.as_deref(), Some("diff"));
        assert_eq!(found.hint.text(), "c635e2b f8a31d2");
        let kept = as_candidate(&found.hint, Resolution::SeveralHints).unwrap();
        assert_eq!(kept.resolution.commit(), None);
    }
}
