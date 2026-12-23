//! 前端使用的 TypeScript 类型，由这里的 Rust 类型生成。
//!
//! 平时的测试只核对 `ui/src/bridge/types.ts` 是否最新。修改类型后重新生成：
//!
//! ```sh
//! UPDATE_BINDINGS=1 cargo test --lib bindings
//! ```

use std::any::TypeId;
use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use ts_rs::{Config, TS, TypeVisitor};

use crate::adapters::fs::listing::TextPreview;
use crate::adapters::sqlite::{LinkSeen, ProjectEdit, ReviewDecision};
use crate::app;
use crate::error::AppError;

struct Declarations {
    config: Config,
    seen: HashSet<TypeId>,
    found: BTreeMap<String, String>,
}

impl TypeVisitor for Declarations {
    fn visit<T: TS + 'static + ?Sized>(&mut self) {
        if !self.seen.insert(TypeId::of::<T>()) {
            return;
        }
        T::visit_dependencies(self);
        T::visit_generics(self);
        // 基本类型和容器没有自己的声明。
        if T::output_path().is_some() {
            let docs = T::docs().unwrap_or_default();
            let declaration = format!("{docs}export {}", T::decl(&self.config));
            // ts-rs 在注释之后会留下行末空格。
            let declaration = declaration.lines().map(str::trim_end);
            let declaration = declaration.flat_map(|line| [line, "\n"]).collect();
            self.found.insert(T::ident(&self.config), declaration);
        }
    }
}

fn generate() -> String {
    let mut types = Declarations {
        // 毫秒时间和计数都在双精度整数范围内，前端当作普通数字使用。
        config: Config::new().with_large_int("number"),
        seen: HashSet::new(),
        found: BTreeMap::new(),
    };
    macro_rules! visit {
        ($($name:ty),+ $(,)?) => { $(types.visit::<$name>();)+ };
    }
    // 命令直接收发的类型。它们引用的类型会自动包含进来。
    visit!(
        AppError,
        LinkSeen,
        ProjectEdit,
        ReviewDecision,
        TextPreview,
        app::AccessOutcome,
        app::BookmarkDraft,
        app::Comparison,
        app::LocalChanges,
        app::MaterialDetail,
        app::OpenTarget,
        app::Overview,
        app::Place,
        app::ProjectView,
        app::RelocationPreview,
        app::RemovalPreview,
        app::ResumePlan,
        app::Revision,
        app::RevisionMatches,
        app::RunFrame,
        app::RunPreview,
        app::RunView,
        app::ScanEvent,
        app::ScanReport,
        app::SearchResults,
        app::TaskBoard,
        app::TaskDraft,
        app::Tools,
        app::Update,
    );
    let mut text = String::from("// 由 src-tauri/src/bindings.rs 生成，请不要手工修改。\n");
    for declaration in types.found.values() {
        text.push('\n');
        text.push_str(declaration);
    }
    text
}

#[test]
fn typescript_types_match_the_rust_ones() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../ui/src/bridge/types.ts");
    let expected = generate();
    if std::env::var_os("UPDATE_BINDINGS").is_some() {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, &expected).unwrap();
    }
    let current = std::fs::read_to_string(&file)
        .unwrap_or_default()
        .replace("\r\n", "\n");
    assert!(
        current == expected,
        "ui/src/bridge/types.ts 不是最新，请用 UPDATE_BINDINGS=1 重新生成。"
    );
}
