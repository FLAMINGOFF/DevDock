//! 已登记对象：扫描根、项目、工作树和资料关联。

use serde::{Deserialize, Serialize};

use super::ids::{MaterialId, ProjectId, RootId, WorktreeId};
use super::location::PathKey;
use super::marker::Marker;
use super::material::LinkState;
use super::oid::Oid;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Root {
    pub id: RootId,
    pub key: PathKey,
    pub display_path: String,
    /// 最近一次完成扫描的时间。
    pub scanned_ms: Option<i64>,
}

/// 是否允许运行只读 Git 查询。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GitAccess {
    Ask,
    Allowed,
    Denied,
}

impl GitAccess {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::Allowed => "allowed",
            Self::Denied => "denied",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "ask" => Some(Self::Ask),
            "allowed" => Some(Self::Allowed),
            "denied" => Some(Self::Denied),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    pub id: ProjectId,
    pub root_id: RootId,
    pub key: PathKey,
    pub display_path: String,
    /// 显示名，用户可改。匹配资料时用目录名，不用它。
    pub name: String,
    pub pinned: bool,
    /// 最近一次由用户主动打开的时间。扫描不会改动它。
    pub last_opened_ms: Option<i64>,
    pub markers: Vec<Marker>,
    pub git_access: GitAccess,
    pub hidden: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Worktree {
    pub id: WorktreeId,
    pub project_id: ProjectId,
    pub key: PathKey,
    pub display_path: String,
    /// 分支与 HEAD 是上次核对时的缓存，展示时须带上 `checked_ms`。
    pub branch: Option<String>,
    pub head: Option<Oid>,
    pub checked_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaterialLink {
    pub material_id: MaterialId,
    pub project_id: ProjectId,
    pub root_id: RootId,
    pub key: PathKey,
    pub display_path: String,
    /// 目录名中的原始提示，不随解析结果改变。
    pub hint: String,
    pub oid: Option<Oid>,
    pub state: LinkState,
}
