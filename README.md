# DevDock

**Pick up exactly where you left off.**

DevDock 是面向多项目开发者的本地桌面工作台。打开昨天的项目，核对当时的工作树和报告，查看代码变化，再决定要不要重启服务。

> 当前进度：桌面版可以从源码构建并日常使用，能扫描工作区、比较工作树与版本、整理资料、运行任务和本地服务、保存和恢复书签。还没有安装包。

## 开发进度

| 阶段 | 可验证的成果 | 状态 |
| --- | --- | --- |
| M0 · 本地核心 | 同一提交下的多份资料彼此独立，重扫不覆盖人工选择 | 已完成 |
| M1 · 桌面工作台 | 扫描选定目录，比较工作树与版本，恢复书签并提示版本变化 | 已完成 |
| M2 · 任务与服务 | 预览运行计划，查看日志，验证就绪状态，只停止应用管理的进程 | 已完成 |
| M3 · Windows 试用版 | 可安装的构建、独立示例和可复现的验收步骤 | 未开始 |

技术路线为 Tauri 2、Rust、React、TypeScript 和 SQLite。首版面向 Windows，系统进程与路径处理通过平台接口隔离。

## 运行桌面版

| 需要 | 说明 |
| --- | --- |
| Git 2.36 或更高版本 | 找不到时仍能登记目录和保存书签，但不显示分支与提交 |
| Node.js 22.12 或更高版本 | 构建界面 |
| Rust 1.94 或更高版本 | 构建核心与桌面外壳 |
| Windows：Visual Studio 生成工具的「使用 C++ 的桌面开发」 | 界面使用系统自带的 WebView2 |
| Linux（仅用于开发）：`libwebkit2gtk-4.1-dev` | Debian 与 Ubuntu 的包名 |

```sh
npm install
npm run tauri dev
```

第一次启动可以选「打开样例」。样例项目全部虚构，由本机 Git 现场生成，数据文件和目录都与真实工作区分开。选「添加工作区」后只列出目录和文件名，逐个项目允许之后才会运行只读 Git 查询。

工作区位置、资料确认、书签和设置保存在 `%LOCALAPPDATA%\io.github.flamingoff.devdock`，不包含源码和报告正文。设置环境变量 `DEVDOCK_DATA_DIR` 可以换到别的目录，方便试验而不影响日常数据。

## 运行任务和本地服务

在项目的「任务与服务」里新建任务。任务是一个程序加上它的参数，程序可以在项目目录里，例如 `bin/harbor.exe`，也可以是 `go` 这样的本机工具。工具第一次使用时需要确认位置。

- **启动前核对。** 每次运行都先列出确切的命令、目录和参数，确认后才启动。程序以你的权限运行，DevDock 不能限制它读写哪些文件，只运行你信任的代码。
- **端口。** 参数每行写一个，其中的 `{port}` 会换成端口号，例如 `127.0.0.1:{port}`。端口被占用时，DevDock 说明由谁占用，并建议一个空闲端口，不会结束占用它的程序。
- **就绪检查。** 服务可以设置一个 HTTP 地址，状态码和 JSON 字段都符合，并且端口确实由这次运行监听，才显示「已就绪」。
- **停止。** 先请程序自行退出，没有响应时由你决定是否强制结束。它启动的子进程会一并结束。
- **退出。** 还有任务在运行时，可以先停止再退出，也可以把窗口收进托盘继续运行。

任务不经过命令行解释，所以不能直接运行 `.cmd`、`.bat` 和 `package.json` 里的脚本。以 Vite 项目为例，程序填本机工具 `node`，参数第一行填 `node_modules/vite/bin/vite.js`。

## 在命令行查看扫描结果

不启动界面也能查看核心的扫描与归组结果。在 `src-tauri` 目录执行以下命令，此时不需要 Node.js 和界面依赖。

```sh
cargo run --example scan -- --sample
cargo run --example scan -- D:\work --allow HarborAPI
```

第一条命令在临时目录生成虚构样例，再列出工作树、资料候选和普通目录。第二条扫描真实目录，只有写在 `--allow` 后面的项目才会运行只读 Git 查询。结果默认写入临时数据文件，退出后删除。加上 `--data <目录>` 会保留下来，把 `DEVDOCK_DATA_DIR` 设为同一个目录启动桌面版即可看到。

## 运行测试

| 范围 | 命令 | 需要 |
| --- | --- | --- |
| 数据库契约与升级 | `python -B -m unittest discover -s tests -v` | Python 3.10 或更高版本，内置 SQLite 3.38 或更高版本 |
| 核心：格式与静态检查 | `cargo fmt --check`、`cargo clippy --all-targets -- -D warnings` | Rust，在 `src-tauri` 目录执行 |
| 核心：单元与集成测试 | `cargo test` | Rust 与系统 Git，在 `src-tauri` 目录执行 |
| 界面：格式、静态检查与类型 | `npm run check`、`npm run build` | Node.js |
| 界面：组件测试 | `npm test` | Node.js |
| 桌面版：端到端测试 | `npm run test:desktop` | 见下文 |

测试在临时目录现场生成仓库和资料，不读取本机项目，也不访问网络。设计稿中关于目录、版本和资料的验收用例对应 [acceptance.rs](src-tauri/tests/acceptance.rs)，任务的验收用例对应 [tasks.rs](src-tauri/tests/tasks.rs) 和 [process_tree.rs](src-tauri/tests/process_tree.rs)，隔天接着做的各种情况对应 [daily_use.rs](src-tauri/tests/daily_use.rs)，只读承诺对应 [read_only.rs](src-tauri/tests/read_only.rs)。

端到端测试通过 WebDriver 操作真实的桌面程序，先执行一次构建：

```sh
npm run tauri build -- --debug --no-bundle
cargo build --manifest-path src-tauri/Cargo.toml --example scan --bin harbor-demo
npm run test:desktop
```

Windows 需要与 WebView2 同版本的 [msedgedriver](https://developer.microsoft.com/microsoft-edge/tools/webdriver/)，并把它所在的目录写入环境变量 `EDGEWEBDRIVER`。Linux 需要 `webkitgtk-webdriver`，较早的发行版里叫 `webkit2gtk-driver`。系统的目录选择窗口不受 WebDriver 控制，测试改用示例程序登记工作区。

界面使用的类型由 Rust 生成。改动命令的参数或返回值之后，在 `src-tauri` 目录以环境变量 `UPDATE_BINDINGS=1` 执行 `cargo test --lib bindings`，更新 [types.ts](ui/src/bridge/types.ts)。

## 体验原型

[docs/prototype.html](docs/prototype.html) 是开发之前的交互原型，用新版 Edge 或 Chrome 打开即可，无需安装依赖。它只使用虚构数据，不读取本机项目，也不启动进程。

## 开发资料

- [故障排查](docs/troubleshooting.md) 按现象列出常见问题、原因和处理办法。
- [产品与技术设计](docs/design.md) 包含使用流程、架构图、Git 查询、运行状态、前后端接口与验收清单。
- [SQLite 建表草案](docs/schema.sql) 定义 9 张表及跨项目引用、运行记录、书签快照等约束。之后的结构变化写在 [migrations](src-tauri/migrations)，升级前会自动备份。
- [数据库契约测试](tests/test_schema.py) 使用虚构样本和内存数据库，[升级测试](tests/test_migrations.py) 在升级后的数据上重复同一组契约。
- [开发指南](CLAUDE.md) 列出第一条集成测试、实现顺序和工程边界。
