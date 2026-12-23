# 实测结果

0.1.0 试用版的测试记录，更新于 2026 年 12 月 23 日。测试都在仓库里，可以按 [README](../README.md#运行测试) 的说明重做。项目、提交和报告由测试现场生成，不使用真实项目。

## 在哪里测的

| 项目 | Windows | Linux |
| --- | --- | --- |
| 系统 | Windows Server 2025，内部版本 26100，x64 | Ubuntu 26.04，x64 |
| Git | 2.56.1 | 2.56.1 |
| 核心的单元与集成测试 | 通过 | 通过 |
| 桌面版端到端测试，3 个流程 | 通过 | 通过 |
| 安装、启动后显示首页、关闭、覆盖安装、卸载 | 通过 | 不适用 |

每次推送都会由 [CI](../.github/workflows/ci.yml) 重新运行一遍。界面的组件测试和数据库契约测试与系统无关，只在 Linux 上运行。

核心测试另外在 Linux 上用 Git 2.37.0 和 2.43.0 跑过，都通过。最低要求 2.36 来自 `git worktree list -z`，这个版本本身没有测过。

## 验收用例

编号和要求见[设计稿](design.md#plan)。除特别注明外，下面的结果在两个系统上都得到验证。

| 编号 | 观察到的结果 | 测试 |
| --- | --- | --- |
| G1 | 七个目录归为 1 个仓库、1 个工作树和 6 份资料，其中 5 份解析到提交，1 份保留原短号。用短号能同时找到第五、六轮报告 | [acceptance.rs](../src-tauri/tests/acceptance.rs)、[daily_use.rs](../src-tauri/tests/daily_use.rs) |
| G2 | 两个工作树提交相同时比较为空，仍能定位只在其中一个里修改的文件。远程地址相同的两份克隆分开列出 | [first_slice.rs](../src-tauri/tests/first_slice.rs)、[acceptance.rs](../src-tauri/tests/acceptance.rs) |
| G3 | 中文、空格和括号的名称正常匹配，目录联接的循环不展开，工作区之外的工作树只提示位置。没有权限的目录说明原因。同一仓库的工作树分在 C 盘和 D 盘时仍是一个项目。工作区互相嵌套，或者工作树和项目分在两个工作区时，各自的扫描结果都是完整的。移除其中一个之后，留在外面的工作树只列一次，绑定着它的书签和任务都保留 | [acceptance.rs](../src-tauri/tests/acceptance.rs)、[workspaces.rs](../src-tauri/tests/workspaces.rs) |
| G4 | 没有 Git、空仓库、分离的提交各有说明。构造出短号相同的两个提交后，列出两者由用户选择。没有许可的项目不运行任何 Git 命令 | [acceptance.rs](../src-tauri/tests/acceptance.rs) |
| M1 | 确认第六轮、忽略第五轮之后，重新扫描和重新启动都保持各自的状态，目录没有改动。手工添加的资料也不会被重新扫描收回 | [first_slice.rs](../src-tauri/tests/first_slice.rs)、[materials.rs](../src-tauri/tests/materials.rs)、[sample.test.mjs](../tests/desktop/sample.test.mjs) |
| R1 | 双击只启动一次。端口被别的程序占用时说明是谁，并建议另一个端口。别的程序返回相同的健康响应时不显示已就绪。那些程序始终继续运行 | [tasks.rs](../src-tauri/tests/tasks.rs)、[tasks.test.mjs](../tests/desktop/tasks.test.mjs) |
| R2 | 停止之后子进程一并结束，同时运行的无关服务不受影响。强行结束 DevDock 之后进程树没有残留，这一条只在 Windows 上成立。重新打开后记录为中断，旧记录不能用来结束进程 | [process_tree.rs](../src-tauri/tests/process_tree.rs)、[tasks.rs](../src-tauri/tests/tasks.rs) |
| R3 | 两条输出流同时不停写入，夹杂 60 万字节的单行时，保留的内容不超过上限，省略的行数有提示，仍能正常停止 | [tasks.rs](../src-tauri/tests/tasks.rs) |
| B1 | 目录改名、任务改版、提交前进和资料改绑逐项列出。恢复位置不切换分支、不改文件，也不运行任务。之后只改备注，书签原有的目录、资料和任务都保留 | [daily_use.rs](../src-tauri/tests/daily_use.rs)、[bookmarks.rs](../src-tauri/tests/bookmarks.rs)、[tasks.rs](../src-tauri/tests/tasks.rs)、[workspace.test.mjs](../tests/desktop/workspace.test.mjs) |
| D1 | 取消扫描、数据库写入失败和迟到的旧结果都不会覆盖确认过的关系和书签，也不会清理后来登记的工作树，失败后可以重试。没有扫描完整时，「上次完整扫描」的时间不变。任务的结果暂时写不进去时会自动补写 | [acceptance.rs](../src-tauri/tests/acceptance.rs)、[order.rs](../src-tauri/tests/order.rs)、[workspaces.rs](../src-tauri/tests/workspaces.rs)、[tasks.rs](../src-tauri/tests/tasks.rs) |

设计稿没有编号的几类情况也有测试：

- **只读。** 查询前后逐字节比较整个仓库，仓库配置里指定的外部程序不会运行，缺少的对象不会去远程下载，见 [read_only.rs](../src-tauri/tests/read_only.rs)。
- **同一个位置换过仓库。** 独立的克隆改成工作树，工作树的位置放进另一个仓库，目录只改了大小写，这些情况都不会混用两个仓库的记录，见 [replaced.rs](../src-tauri/tests/replaced.rs)。改大小写的用例只能在 Windows 上运行。
- **两个项目合并。** 书签、任务和资料关联都保留。两边对同一份资料的决定不同就不合并，写入前最后一刻才出现的不同也能发现，见 [materials.rs](../src-tauri/tests/materials.rs) 和 [replaced.rs](../src-tauri/tests/replaced.rs)。
- **看完预览后记录又变了。** 移除工作区、改用新位置和更新书签时，内容和预览里的不同就什么也不改，要求重新核对，见 [workspaces.rs](../src-tauri/tests/workspaces.rs)、[daily_use.rs](../src-tauri/tests/daily_use.rs) 和 [bookmarks.rs](../src-tauri/tests/bookmarks.rs)。
- **系统时间往回调。** 运行记录、书签和最近打开的项目仍按实际的先后排列，工作树照常刷新，运行预览随即失效，见 [clock.rs](../src-tauri/tests/clock.rs)。
- **本地改动的数量。** 同一个文件只算一次，未跟踪的文件逐个列出，太多时才只列目录，见 [local_changes.rs](../src-tauri/tests/local_changes.rs)。
- **旧的数据文件。** 旧版本的文件升级后保留全部记录，其中不能识别的任务单独停用。更新的或无法识别的版本一律拒绝，文件逐字节不变，见 [upgrade.rs](../src-tauri/tests/upgrade.rs) 和 [sqlite/mod.rs](../src-tauri/src/adapters/sqlite/mod.rs)。

首个试用版经过两轮复审，先后列出 22 个和 7 个问题，都已修复。附带的 37 个用例也由 CI 每次重新运行，见[第一轮](reviews/pr-1-3603026/修复记录.md)和[第二轮](reviews/pr-1-233cddc/修复记录.md)的修复记录。

## 性能

| 操作（毫秒） | 次数 | 中位数 | P95 | 最大 | 目标 P95 |
| --- | --- | --- | --- | --- | --- |
| 热启动到项目可以点击 | 30 | 418 | 481 | 489 | 1,000 |
| 冷启动到项目可以点击 | 30 | 1,998 | **4,168** | 20,725 | 1,000 |
| 按名称或短号查找 | 60 | 1 | 9 | 15 | 100 |
| 改动文件到状态刷新 | 30 | 345 | 396 | 401 | 2,000 |
| 有任务不停输出时，按名称或短号查找 | 60 | 1 | 4 | 4 | 100 |
| 有任务不停输出时，改动文件到状态刷新 | 30 | 358 | 369 | 371 | 2,000 |

除冷启动之外都达到了[设计稿的目标](design.md#性能目标与取证)。

**冷启动超出目标，时间花在 WebView2 上。** 每次都先清空系统的文件缓存，相当于开机后第一次打开。按中位数算，WebView2 的进程在 0.1 秒时出现，1.8 秒时开始载入页面，再过大约 0.2 秒就能点击项目。中间的 1.7 秒是 WebView2 从磁盘读取并启动自己，DevDock 只能等待，长短主要取决于磁盘。最慢的一次用了 20.7 秒，前 20.3 秒都还没有开始载入页面。

**不同的虚拟机差别很大。** 同样的测量前后做过十多次，冷启动的 P95 在 1.8 到 8.0 秒之间，热启动的 P95 在 0.4 到 0.7 秒之间。其中有三次的代码完全相同，冷启动的 P95 也有 1,951、3,289 和 1,958 毫秒的差别，所以不能靠比较两次测量来判断程序变快还是变慢。

在一台机器上第一次启动更慢，用了 5 到 13 秒，这时 WebView2 还要建立自己的数据目录。

测量的条件：

- **机器。** CI 的虚拟机，Windows Server 2025，AMD EPYC 9V45 的 4 个逻辑核心，16 GB 内存，Git 2.56.1。没有在日常使用的电脑上测过。
- **数据。** 100 个 Git 仓库，每个 1,000 个文件，全部允许读取。文件都已提交，没有忽略规则和依赖目录。
- **程序。** 提交 `8a08179`，与正式版同样优化，多出一个供测试连接的调试端口。
- **方法。** 冷启动和热启动交替进行，从启动进程计时到首页的项目可以点击。查找和刷新从输入文字、写入文件计时到页面显示出结果。

脚本是 [measure.mjs](../tests/desktop/measure.mjs)，每次运行的原始数字在 CI 的「性能测量」里。

## 没有测到的部分

- **Windows 10 和 ARM64。** 测试用的 Windows Server 2025 与 Windows 11 24H2 内部版本相同。Windows 10 没有实测，安装包只有 x64。
- **安装界面。** 自动测试使用静默安装。安装和卸载的向导另外在 Windows 上逐页看过，没有看到 SmartScreen 提示，也没有遇到需要下载 WebView2 的情况。
- **系统窗口和托盘图标。** WebDriver 不能操作它们。目录选择窗口由测试另外操作，资源管理器里选中的文件由测试核对。托盘图标和它的菜单、选择程序的窗口、用编辑器打开，都在 Windows 上逐个试过，没有自动测试。
- **网络盘、移动硬盘和同步目录。** 它们的变化通知和文件标识可能与本地 NTFS 不同。
- **显示和输入。** 没有检查高分屏缩放、多个显示器、实际的中文输入法和读屏软件。
- **日常使用。** 设计稿建议用一周，记录选错目录的次数和定位资料的耗时。这需要在真实工作中进行。
