//! 样例仓库的五个提交。
//!
//! 每个文件写明当前行数，以及四个旧提交相对当前版本的（新增，删除）行数。生成器据此反推旧
//! 内容，所以样例的比较结果与设计稿的演示一致：第四轮到当前为 25 个文件、+1024、−276。

use std::fmt::Write;

/// 从旧到新。前三个分别对应第二、三、四轮，最后一个对应第五、六轮。
const MESSAGES: [&str; 5] = [
    "整理管理接口与安装流程",
    "补充代理路由与健康检查",
    "修复重启后的状态残留",
    "调整默认配置目录",
    "补全安装与路由测试",
];
/// 2026-03-02 09:00 +1100
const FIRST_COMMIT: i64 = 1_772_402_400;
const DAY: i64 = 24 * 60 * 60;

type Delta = (usize, usize);

/// 路径、当前行数、（上次提交、第四轮、第三轮、第二轮）到当前版本的差异。
const FILES: [(&str, usize, [Delta; 4]); 37] = [
    ("README.md", 99, [(4, 0), (11, 6), (44, 19), (88, 19)]),
    (
        "cmd/harbor/routes_test.go",
        163,
        [(69, 0), (79, 0), (115, 0), (163, 0)],
    ),
    (
        "cmd/harbor/setup_cmd.go",
        190,
        [(57, 8), (65, 30), (103, 37), (168, 37)],
    ),
    (
        "internal/config/files.go",
        132,
        [(11, 1), (21, 16), (62, 32), (106, 32)],
    ),
    (
        "internal/setup/install.go",
        126,
        [(14, 0), (24, 19), (60, 32), (106, 32)],
    ),
    (
        "internal/setup/install_test.go",
        119,
        [(22, 0), (28, 0), (69, 0), (119, 0)],
    ),
    (
        "internal/manager/manager.go",
        171,
        [(76, 5), (82, 27), (101, 44), (133, 26)],
    ),
    (
        "internal/manager/manager_test.go",
        171,
        [(84, 0), (95, 0), (125, 0), (171, 0)],
    ),
    (
        "internal/proxy/routes_test.go",
        105,
        [(4, 0), (12, 0), (53, 0), (105, 0)],
    ),
    (
        "cmd/harbor/demo_cmd.go",
        146,
        [(0, 0), (29, 19), (63, 35), (122, 35)],
    ),
    (
        "internal/config/files_test.go",
        120,
        [(0, 0), (52, 0), (92, 0), (120, 0)],
    ),
    (
        "internal/config/defaults.go",
        101,
        [(0, 0), (36, 23), (57, 31), (94, 31)],
    ),
    (
        "internal/setup/wizard.go",
        114,
        [(0, 0), (46, 13), (76, 22), (104, 22)],
    ),
    (
        "internal/manager/state.go",
        131,
        [(0, 0), (35, 21), (59, 27), (119, 27)],
    ),
    (
        "internal/manager/state_test.go",
        125,
        [(0, 0), (40, 0), (71, 0), (125, 0)],
    ),
    (
        "internal/proxy/routes.go",
        114,
        [(0, 0), (25, 13), (57, 19), (83, 19)],
    ),
    (
        "internal/proxy/rewrite.go",
        137,
        [(0, 0), (40, 23), (58, 27), (125, 27)],
    ),
    (
        "internal/health/check.go",
        160,
        [(0, 0), (47, 21), (70, 28), (136, 28)],
    ),
    (
        "internal/health/check_test.go",
        115,
        [(0, 0), (37, 0), (62, 0), (115, 0)],
    ),
    (
        "internal/store/store.go",
        163,
        [(0, 0), (43, 6), (83, 17), (133, 17)],
    ),
    (
        "internal/store/store_test.go",
        107,
        [(0, 0), (41, 0), (77, 0), (107, 0)],
    ),
    (
        "internal/logs/tail.go",
        77,
        [(0, 0), (23, 7), (44, 10), (67, 10)],
    ),
    (
        "internal/web/server.go",
        134,
        [(0, 0), (44, 9), (81, 21), (127, 21)],
    ),
    (
        "internal/web/server_test.go",
        84,
        [(0, 0), (39, 0), (59, 0), (84, 0)],
    ),
    (
        "scripts/verify.ps1",
        99,
        [(0, 0), (30, 23), (62, 30), (93, 30)],
    ),
    (
        "internal/proxy/rewrite_test.go",
        123,
        [(0, 0), (0, 0), (90, 0), (123, 0)],
    ),
    (
        "internal/health/report.go",
        119,
        [(0, 0), (0, 0), (76, 7), (100, 7)],
    ),
    (
        "internal/store/migrate.go",
        237,
        [(0, 0), (0, 0), (175, 14), (218, 14)],
    ),
    (
        "internal/logs/tail_test.go",
        142,
        [(0, 0), (0, 0), (100, 0), (142, 0)],
    ),
    (
        "internal/ports/scan.go",
        169,
        [(0, 0), (0, 0), (100, 9), (160, 9)],
    ),
    (
        "internal/ports/scan_windows.go",
        269,
        [(0, 0), (0, 0), (187, 7), (233, 7)],
    ),
    (
        "internal/ports/scan_test.go",
        226,
        [(0, 0), (0, 0), (175, 0), (226, 0)],
    ),
    (
        "internal/web/assets.go",
        184,
        [(0, 0), (0, 0), (109, 9), (154, 9)],
    ),
    (
        "internal/web/page.html",
        268,
        [(0, 0), (0, 0), (185, 12), (237, 12)],
    ),
    (
        "scripts/build.ps1",
        212,
        [(0, 0), (0, 0), (137, 4), (180, 4)],
    ),
    ("docs/operations.md", 86, [(0, 0), (0, 0), (0, 0), (76, 0)]),
    ("docs/setup.md", 165, [(0, 0), (0, 0), (0, 0), (147, 0)]),
];

const FIXED: [(&str, &str); 3] = [
    (".gitignore", "/bin/\n"),
    ("go.mod", "module example.invalid/harbor\n\ngo 1.24\n"),
    (
        "cmd/harbor/main.go",
        "package main\n\n// 虚构样例，不能编译。\nfunc main() {}\n",
    ),
];

/// `git fast-import` 的输入流。内容、作者和时间都固定，因此每次生成的提交编号相同。
pub fn stream() -> Vec<u8> {
    let mut out = String::new();
    for (index, message) in MESSAGES.iter().enumerate() {
        let time = FIRST_COMMIT + index as i64 * 3 * DAY;
        let person = format!("HarborAPI Demo <demo@example.invalid> {time} +1100");
        write!(
            out,
            "commit refs/heads/main\nauthor {person}\ncommitter {person}\n{}deleteall\n",
            data(message)
        )
        .unwrap();
        for (path, text) in FIXED {
            write!(out, "M 100644 inline {path}\n{}", data(text)).unwrap();
        }
        for file in &FILES {
            if let Some(text) = content(file, index) {
                write!(out, "M 100644 inline {}\n{}", file.0, data(&text)).unwrap();
            }
        }
    }
    out.into_bytes()
}

fn data(text: &str) -> String {
    format!("data {}\n{text}\n", text.len())
}

/// 某个提交中的文件内容。相对当前版本全部为新增时，文件在那时还不存在。
fn content((path, lines, deltas): &(&str, usize, [Delta; 4]), commit: usize) -> Option<String> {
    let (added, deleted) = match commit {
        4 => (0, 0),
        older => deltas[3 - older],
    };
    if added == *lines && deleted == 0 {
        return None;
    }
    // 每一行都不重复，因此无论使用哪种差异算法，统计都恰好等于表中的数字。
    let start = (lines - added) / 2;
    let mut text = String::new();
    for line in 0..*lines {
        if line == start {
            for old in 0..deleted {
                writeln!(text, "// {path} 旧版 {commit} 第 {old} 行").unwrap();
            }
        }
        if !(start..start + added).contains(&line) {
            writeln!(text, "// {path} 第 {line} 行，合成内容").unwrap();
        }
    }
    Some(text)
}
