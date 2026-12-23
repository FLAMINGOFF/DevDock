//! 项目标记与技术栈证据。只看文件名，不读内容。

use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
pub enum Marker {
    Git,
    Go,
    Node,
    Rust,
    Python,
    Java,
    Dotnet,
    Cpp,
    Php,
    Ruby,
    /// 仅在手工登记的普通目录上出现，不会单独触发项目识别。
    Web,
    Docs,
}

impl Marker {
    /// 能单独证明「这是一个项目」的文件名。
    pub fn from_file_name(name: &str) -> Option<Self> {
        Some(match name {
            "go.mod" | "go.work" => Self::Go,
            "package.json" | "deno.json" => Self::Node,
            "Cargo.toml" => Self::Rust,
            "pyproject.toml" | "requirements.txt" | "setup.py" | "Pipfile" => Self::Python,
            "pom.xml"
            | "build.gradle"
            | "build.gradle.kts"
            | "settings.gradle"
            | "settings.gradle.kts" => Self::Java,
            "global.json" | "Directory.Build.props" => Self::Dotnet,
            "CMakeLists.txt" | "meson.build" => Self::Cpp,
            "composer.json" => Self::Php,
            "Gemfile" => Self::Ruby,
            _ => {
                let (_, extension) = name.rsplit_once('.')?;
                match extension {
                    "sln" | "slnx" | "csproj" | "fsproj" | "vbproj" => Self::Dotnet,
                    "vcxproj" => Self::Cpp,
                    _ => return None,
                }
            }
        })
    }

    /// 只用来给已登记的普通目录加说明。
    pub fn hint_from_file_name(name: &str) -> Option<Self> {
        let (_, extension) = name.rsplit_once('.')?;
        match extension.to_ascii_lowercase().as_str() {
            "html" | "htm" => Some(Self::Web),
            "md" | "docx" | "pdf" => Some(Self::Docs),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markers_come_from_names_only() {
        assert_eq!(Marker::from_file_name("go.mod"), Some(Marker::Go));
        assert_eq!(Marker::from_file_name("App.csproj"), Some(Marker::Dotnet));
        assert_eq!(Marker::from_file_name("README.md"), None);
        assert_eq!(Marker::from_file_name("index.html"), None);
        assert_eq!(
            Marker::hint_from_file_name("MapGarden.html"),
            Some(Marker::Web)
        );
    }
}
