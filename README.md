# DevDock

**Pick up exactly where you left off.**

DevDock 是面向多项目开发者的本地桌面工作台。打开昨天的项目，核对当时的工作树和报告，查看代码变化，再决定要不要重启服务。

> 当前进度：本地核心已经可用，能在命令行里扫描目录、归组工作树与资料，并只读查询 Git 状态。桌面界面正在开发，还没有可安装的版本。

## 体验原型

下载仓库后，用新版 Edge 或 Chrome 打开 [docs/prototype.html](docs/prototype.html)。无需安装依赖。演示使用虚构项目，操作只影响浏览器内的演示状态，不读取本机项目、不启动进程。

1. 选择 HarborAPI 的第五轮和第六轮验收报告。它们指向同一提交，仍能分别确认关联。
2. 从第四轮报告进入版本对比，切换到「上次提交」查看文件级统计。
3. 在「任务与服务」中模拟端口被占用，再切换到备用端口启动。
4. 保存当前位置，切换到另一个项目，再从续做书签返回。

## 开发进度

| 阶段 | 可验证的成果 | 状态 |
| --- | --- | --- |
| M0 · 本地核心 | 同一提交下的多份资料彼此独立，重扫不覆盖人工选择 | 已完成 |
| M1 · 桌面工作台 | 扫描选定目录，比较工作树与版本，恢复书签并提示版本变化 | 开发中 |
| M2 · 任务与服务 | 预览运行计划，查看日志，验证就绪状态，只停止应用管理的进程 | 未开始 |
| M3 · Windows 试用版 | 可安装的构建、独立示例和可复现的验收步骤 | 未开始 |

技术路线为 Tauri 2、Rust、React、TypeScript 和 SQLite。首版面向 Windows，系统进程与路径处理通过平台接口隔离。

## 运行本地核心

需要 Git 2.36、Rust 1.94 或各自的更高版本，以及 C 编译器（Windows 上安装 Visual Studio 生成工具的「使用 C++ 的桌面开发」）。在 `src-tauri` 目录执行以下命令。

```sh
cargo run --example scan -- --sample
cargo run --example scan -- D:\work --allow HarborAPI
```

第一条命令在临时目录生成虚构样例，再列出工作树、资料候选和普通目录。第二条扫描真实目录，只有写在 `--allow` 后面的项目才会运行只读 Git 查询。两者的结果都写入临时数据文件，退出后删除。

## 运行测试

| 范围 | 命令 | 需要 |
| --- | --- | --- |
| 数据库契约与升级 | `python -B -m unittest discover -s tests -v` | Python 3.10 或更高版本，内置 SQLite 3.38 或更高版本 |
| 核心：格式与静态检查 | `cargo fmt --check`、`cargo clippy --all-targets -- -D warnings` | Rust，在 `src-tauri` 目录执行 |
| 核心：单元与集成测试 | `cargo test` | Rust 与系统 Git，在 `src-tauri` 目录执行 |

测试在临时目录现场生成仓库和资料，不读取本机项目，也不访问网络。设计稿中的验收用例对应 [acceptance.rs](src-tauri/tests/acceptance.rs)，只读承诺对应 [read_only.rs](src-tauri/tests/read_only.rs)。

## 开发资料

- [产品与技术设计](docs/design.md) 包含使用流程、架构图、Git 查询、运行状态、前后端接口与验收清单。
- [SQLite 建表草案](docs/schema.sql) 定义 9 张表及跨项目引用、运行记录、书签快照等约束。之后的结构变化写在 [migrations](src-tauri/migrations)，升级前会自动备份。
- [数据库契约测试](tests/test_schema.py) 使用虚构样本和内存数据库，[升级测试](tests/test_migrations.py) 在升级后的数据上重复同一组契约。
- [开发指南](CLAUDE.md) 列出第一条集成测试、实现顺序和工程边界。
