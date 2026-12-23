# DevDock

**Pick up exactly where you left off.**

DevDock 是面向多项目开发者的本地桌面工作台。打开昨天的项目，核对当时的工作树和报告，查看代码变化，再决定要不要重启服务。

> 当前进度：首个 Windows 试用版可以安装使用，还没有正式发布。各阶段的状态见[开发进度](#开发进度)。

![半分钟演示：搜索提交编号，打开两份报告，比较版本，启动服务并处理端口冲突，最后保存位置](docs/images/demo.webp)

画面录自 Windows 上的真实程序，项目、提交和报告来自自带的样例，全部虚构。

## 安装

需要 64 位的 Windows 10 或 11，以及 [Git](https://git-scm.com/downloads/win) 2.36 或更高版本。没有 Git 也能登记目录和保存书签，只是不显示分支与提交。

1. 打开 [CI 的运行记录](https://github.com/FLAMINGOFF/DevDock/actions/workflows/ci.yml?query=is%3Asuccess)，进入最近一次成功的运行，在页面底部的 Artifacts 里下载 `DevDock_0.1.0_x64-setup.exe`。下载需要登录 GitHub，文件保留 90 天。
2. 双击安装，不需要管理员权限。安装程序还没有代码签名，Windows 提示「已保护你的电脑」时，确认文件来自本仓库，再点「更多信息」和「仍要运行」。

更新时直接安装新版本，你的记录会保留。卸载在系统设置的「应用」里进行，默认也保留记录。安装和使用中的问题见[故障排查](docs/troubleshooting.md)。

## 第一次使用

1. **先看样例。** 选「打开样例」，照着上面的演示走一遍。样例由本机 Git 现场生成，数据文件和目录都与真实工作区分开。
2. **添加工作区。** 选一个存放项目的目录。DevDock 只列出其中的目录和文件名，逐个项目允许之后，才会运行只读的 Git 查询。
3. **整理资料。** 名称里带提交编号的目录会作为建议出现。其他目录可以手工添加，重新扫描时会保留。确认或忽略只影响 DevDock 的记录，不移动文件。
4. **保存位置。** 离开之前写一句下一步。下次从首页继续时，会先列出这段时间里的变化，不会自动运行任何任务。
5. **不再需要时移除。** 在「扫描结果」页移除工作区。移除之前会列出一并删除的记录，磁盘上的文件不变。

工作区位置、资料确认、任务、书签和设置保存在 `%LOCALAPPDATA%\io.github.flamingoff.devdock`，不包含源码、报告正文和程序输出，也不会上传。

## 运行任务和本地服务

在项目的「任务与服务」里新建任务。任务是一个程序加上它的参数，程序可以在项目目录里，例如 `bin/harbor.exe`，也可以是 `go` 这样的本机工具。工具第一次使用时需要确认位置。

- **启动前核对。** 每次运行都先列出确切的命令、目录和参数，确认后才启动。程序以你的权限运行，DevDock 不能限制它读写哪些文件，只运行你信任的代码。
- **端口。** 参数每行写一个，其中的 `{port}` 会换成端口号，例如 `127.0.0.1:{port}`。端口被占用时，DevDock 说明由谁占用，并建议一个空闲端口，不会结束占用它的程序。
- **就绪检查。** 服务可以设置一个 HTTP 地址，状态码和 JSON 字段都符合，并且端口确实由这次运行监听，才显示「已就绪」。
- **停止。** 先请程序自行退出，没有响应时由你决定是否强制结束。它启动的子进程会一并结束。
- **退出。** 还有任务在运行时，可以先停止再退出，也可以把窗口收进托盘继续运行。

任务不经过命令行解释，所以不能直接运行 `.cmd`、`.bat` 和 `package.json` 里的脚本。以 Vite 项目为例，程序填本机工具 `node`，参数第一行填 `node_modules/vite/bin/vite.js`。

## 限制

- 只为 Windows 提供安装包。Linux 版本用于开发和测试，没有托盘图标，强行结束时也不能回收任务启动的子进程。
- 没有代码签名，也不会自动更新。
- 扫描到工作区下面两级为止。单仓多包算一个项目，子包用任务的运行目录区分。
- 不访问远程仓库，也不修改仓库。创建工作树、切换分支、合并和提交请继续使用 Git。
- 任务直接启动程序，不经过命令行，不能逐个设置环境变量，也没有多个服务之间的启动顺序。
- 查找只覆盖项目、分支、提交编号和资料文件名，不检索文件内容。

更完整的范围和后续计划见[设计稿](docs/design.md)。

## 从源码运行

| 需要 | 说明 |
| --- | --- |
| Git 2.36 或更高版本 | 测试也要用到它 |
| Node.js 22.12 或更高版本 | 构建界面 |
| Rust 1.94 或更高版本 | 构建核心与桌面外壳 |
| Windows：Visual Studio 生成工具的「使用 C++ 的桌面开发」 | 界面使用系统自带的 WebView2 |
| Linux（仅用于开发）：`libwebkit2gtk-4.1-dev` | Debian 与 Ubuntu 的包名 |

```sh
npm install
npm run tauri dev
```

设置环境变量 `DEVDOCK_DATA_DIR` 可以把数据换到别的目录，方便试验而不影响日常记录。要运行样例里的服务，请在生成样例之前执行一次 `cargo build --manifest-path src-tauri/Cargo.toml --bin harbor-demo`，安装版已经带上了它。

### 构建安装包

在 Windows 上执行：

```sh
npm run tauri build
```

结果是 `src-tauri/target/release/bundle/nsis/DevDock_<版本>_x64-setup.exe`，约 4 MB，版本号取自 [Cargo.toml](src-tauri/Cargo.toml)。Visual C++ 运行库已经链接进程序，用户不必另外安装。第一次构建会从 GitHub 下载打包工具 NSIS。

执行 `node tests/desktop/installer.mjs` 会把它静默安装到当前用户，再启动、关闭、覆盖安装和卸载。已经装有 DevDock 的电脑会直接退出，不做任何改动。

## 在命令行查看扫描结果

不启动界面也能查看核心的扫描与归组结果。在 `src-tauri` 目录执行以下命令，此时不需要 Node.js 和界面依赖。

```sh
cargo run --example scan -- --sample
cargo run --example scan -- D:\work --allow HarborAPI --allow team/App
```

第一条命令在临时目录生成虚构样例，再列出工作树、资料候选和普通目录。第二条扫描真实目录，只有写在 `--allow` 后面的项目才会运行只读 Git 查询。`--allow` 接受相对工作区的位置，目录名只出现一次时也可以只写目录名。有一个对不上或分不清，就列出找到的位置并以错误结束，全部不许可。结果默认写入临时数据文件，退出后删除。加上 `--data <目录>` 会保留下来，把 `DEVDOCK_DATA_DIR` 设为同一个目录启动桌面版即可看到。

## 运行测试

| 范围 | 命令 | 需要 |
| --- | --- | --- |
| 数据库契约与升级 | `python -B -m unittest discover -s tests -v` | Python 3.10 或更高版本，内置 SQLite 3.38 或更高版本 |
| 核心：格式与静态检查 | `cargo fmt --check`、`cargo clippy --all-targets -- -D warnings` | Rust，在 `src-tauri` 目录执行 |
| 核心：单元与集成测试 | `cargo test` | Rust 与系统 Git，在 `src-tauri` 目录执行 |
| 界面：格式、静态检查与类型 | `npm run check`、`npm run build` | Node.js |
| 界面：组件测试 | `npm test` | Node.js |
| 两轮复审附带的 37 个用例 | `node tests/review.mjs rust`、`node tests/review.mjs ui` | 与核心测试、组件测试相同 |
| 桌面版：端到端测试 | `npm run test:desktop` | 见下文 |
| 安装包：安装、启动、覆盖安装和卸载 | `node tests/desktop/installer.mjs` | Windows，并已构建安装包 |

测试在临时目录现场生成仓库和资料，不读取本机项目，也不访问网络。每个验收用例由哪些测试验证、在哪些系统上通过、性能数字和没有测到的部分，都写在[实测结果](docs/results.md)里。

端到端测试通过 WebDriver 操作真实的桌面程序，先执行一次构建：

```sh
npm run tauri build -- --debug --no-bundle
cargo build --manifest-path src-tauri/Cargo.toml --example scan --bin harbor-demo
npm run test:desktop
```

Windows 需要与 WebView2 同版本的 [msedgedriver](https://developer.microsoft.com/microsoft-edge/tools/webdriver/)，并把它所在的目录写入环境变量 `EDGEWEBDRIVER`。Linux 需要 `webkitgtk-webdriver`，较早的发行版里叫 `webkit2gtk-driver`。系统的目录选择窗口不受 WebDriver 控制，测试在 Windows 上直接操作它，在 Linux 上改由示例程序登记工作区。同样的准备之后，还可以执行 `node tests/desktop/measure.mjs` 测量性能，执行 `node tests/desktop/demo.mjs` 重新录制上面的演示。

界面使用的类型由 Rust 生成。改动命令的参数或返回值之后，在 `src-tauri` 目录以环境变量 `UPDATE_BINDINGS=1` 执行 `cargo test --lib bindings`，更新 [types.ts](ui/src/bridge/types.ts)。

## 开发进度

| 阶段 | 可验证的成果 | 状态 |
| --- | --- | --- |
| M0 · 本地核心 | 同一提交下的多份资料彼此独立，重扫不覆盖人工选择 | 已完成 |
| M1 · 桌面工作台 | 扫描选定目录，比较工作树与版本，恢复书签并提示版本变化 | 已完成 |
| M2 · 任务与服务 | 预览运行计划，查看日志，验证就绪状态，只停止应用管理的进程 | 已完成 |
| M3 · Windows 试用版 | 可安装的构建、独立示例和可复现的验收步骤 | 已完成，还没有正式发布 |

技术路线为 Tauri 2、Rust、React、TypeScript 和 SQLite。首版面向 Windows，系统进程与路径处理通过平台接口隔离。

## 体验原型

[docs/prototype.html](docs/prototype.html) 是开发之前的交互原型，用新版 Edge 或 Chrome 打开即可，无需安装依赖。它只使用虚构数据，不读取本机项目，也不启动进程。

## 开发资料

- [故障排查](docs/troubleshooting.md) 按现象列出常见问题、原因和处理办法。
- [产品与技术设计](docs/design.md) 包含使用流程、架构图、Git 查询、运行状态、前后端接口与验收清单。
- [SQLite 建表草案](docs/schema.sql) 定义 9 张表及跨项目引用、运行记录、书签快照等约束。之后的结构变化写在 [migrations](src-tauri/migrations)，升级前会自动备份。
- [数据库契约测试](tests/test_schema.py) 使用虚构样本和内存数据库，[升级测试](tests/test_migrations.py) 在升级后的数据上重复同一组契约。
- 首个试用版经过两轮复审。[第一轮报告](docs/reviews/pr-1-3603026/README.md)列出 22 个问题，[第二轮报告](docs/reviews/pr-1-233cddc/README.md)列出 7 个。[第一轮](docs/reviews/pr-1-3603026/修复记录.md)和[第二轮](docs/reviews/pr-1-233cddc/修复记录.md)的修复记录写明每一项怎样修复、由哪些测试验证。
- [开发指南](CLAUDE.md) 列出第一条集成测试、实现顺序和工程边界。
