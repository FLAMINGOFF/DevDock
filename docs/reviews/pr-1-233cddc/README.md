# DevDock PR #1　修复后复审

**建议继续暂缓合并。** 上一轮 22 个问题的原始复现条件都已通过。扩展检查发现 5 项仍有可复现的变体，另有 2 项相关流程缺陷。优先处理移除预览过期和更新书签丢失定位。两条都会影响 DevDock 保存的记录，本次未观察到磁盘源文件被删除。

[PR #1](https://github.com/FLAMINGOFF/DevDock/pull/1) · [复审版本 233cddc](https://github.com/FLAMINGOFF/DevDock/tree/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b) · [自上次报告以来的变更](https://github.com/FLAMINGOFF/DevDock/compare/db682316dba69d125b88842269cbe1c7e63a8160...233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b) · [上轮 22 项报告](https://github.com/FLAMINGOFF/DevDock/tree/db682316dba69d125b88842269cbe1c7e63a8160/docs/reviews/pr-1-3603026)

核对批次覆盖 16 次修复相关提交、77 个变更文件。复查包括提交与贡献者、修复代码及测试差异、Git 扫描和刷新、工作区移除、资料关系、书签、任务历史、数据库升级、界面交互、CI、桌面和安装包交付证据。本地复测使用独立工作副本。

| 复审结论 | 原编号 | 含义 |
| --- | --- | --- |
| 15 项通过 | 02、03、04、06、08、09、10、11、12、13、17、18、20、21、22 | 既有复现已通过，本轮未发现相关残留 |
| 5 项仍有变体 | 01、05、07、14、19 | 既有复现已通过，更换操作顺序或输入后仍可引发原类型问题 |
| 2 项相关流程有缺陷 | 15、16 | 原来添加工作区和取消扫描的问题已修复。新发现涉及移除工作区、部分扫描的时间展示 |

[复测说明](复测说明.md) · [Rust 测试](src-tauri/tests/) · [界面测试](ui/src/test/) · [测试记录](evidence/) · [上一轮修复记录](../pr-1-3603026/修复记录.md)

本轮以 `233cddc` 为复审版本。其后的 `e6c0936` 和 `0ac4aa6` 仅更新文档。下列新增的 8 个用例保存在本目录，未计入上轮的 29 个用例。

## 扩展用例发现的 7 个问题

8 个新用例在两轮独立执行中重复触发 7 个问题。资料和任务定位各有一个测试，归入同一项。P1 可能在用户未充分知情时改动已保存信息，建议先修。P2 影响状态、选择或结果的正确性。P3 影响状态文案和时间的可信度。

### 1　P1　删除预览过期后仍能确认（原 01）

在 A 保存指向 B 资料的书签。请求尚未返回时关闭保存窗口，打开 B 的移除预览。等保存完成，侧栏已经出现新书签，预览还显示旧结果，移除按钮仍可点击。

界面只按工作区 ID 请求用量，目录变化事件没有让这条查询失效。确认时数据库重新计算清单，会按最新状态清空关联。组件用模拟响应验证预览过期，实际删除范围由事务代码和原有跨根用例核对。

**建议**　书签、资料或项目发生变化时刷新用量并暂停确认。把预览影响清单的版本传入移除事务，发现清单改变就返回新预览并要求重新确认。

[RemoveRoot.tsx L15–22](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/ui/src/features/projects/RemoveRoot.tsx#L15-L22) · [space.tsx L100–134](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/ui/src/bridge/space.tsx#L100-L134) · [catalog.rs L423–454](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/src-tauri/src/adapters/sqlite/catalog.rs#L423-L454) · [复现用例 extra.ui.test.tsx L40](ui/src/test/extra.ui.test.tsx#L40)

### 2　P1　只更新备注会清空先前保存的定位（原 07）

在资料或任务页直接保存默认高亮项，首次保存带有正确 ID。切到“本地改动”，仅编辑下一步并更新同一书签。两条独立用例在第二次请求里分别得到 `materialId = null` 和 `taskId = null`，书签 ID 不变。

首次提交成功只回填了书签 ID。其他标签页再次保存时依赖显式点选的 ID，没有回退到这条书签原有的定位。SQLite 更新会覆盖原字段。

**建议**　打开更新窗口时载入该书签已有的资料、文件和任务，保留默认选择。把用户明确取消勾选与当前页没有选择区分开，并补重启恢复测试。

[BookmarkDialog.tsx L47–90](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/ui/src/features/resume/BookmarkDialog.tsx#L47-L90) · [bookmarks.rs L18–30](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/src-tauri/src/adapters/sqlite/bookmarks.rs#L18-L30) · [复现用例 extra.ui.test.tsx L7](ui/src/test/extra.ui.test.tsx#L7)

### 3　P2　旧刷新会重新写入已经撤销的资料候选（原 19）

刷新 App 时，将短号解析暂停。在另一操作中把原资料目录登记为独立项目，确认候选列表已清空。放行先前的刷新后，两个项目仍在，候选又从 0 变成 1。

写回时检查了来源项目和读取顺序，但新登记的是目标目录，写事务没有重查目标现在是否已被项目或工作树占用。

**建议**　在写事务内按目录键核对当前项目与工作树集合。遇到已占用目录，拒绝写入自动候选并保留手工关系。

[material.rs L238–305](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/src-tauri/src/app/material.rs#L238-L305) · [catalog.rs L501–514](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/src-tauri/src/adapters/sqlite/catalog.rs#L501-L514) · [materials.rs L154–180](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/src-tauri/src/adapters/sqlite/materials.rs#L154-L180) · [复现用例 extra_data.rs L9](src-tauri/tests/extra_data.rs#L9)

### 4　P2　手工登记的项目自身作为子根时仍被漏列（原 14）

在父工作区手工登记不含项目标记的 Notes，外层扫描能列出它。再把 Notes 自身添加为工作区。子根状态为 `Complete`，项目列表为空，数据库里保留一个项目。

普通目录枚举略过根自身，项目组装依赖已枚举目录。上轮包含 go.mod 的子项目场景已修好。

**建议**　将根目录自身也按规范路径查询已登记项目。匹配到已有项目时复用其 ID，以空相对路径展示。

[discover.rs L220–237](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/src-tauri/src/adapters/fs/discover.rs#L220-L237) · [scan.rs L407–425](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/src-tauri/src/app/scan.rs#L407-L425) · [复现用例 extra_data.rs L104](src-tauri/tests/extra_data.rs#L104)

### 5　P2　移除次工作区后同一工作树被列为区内和区外（原 15）

添加跨根工作树并绑定书签，随后移除次工作区并刷新。书签得到保留，同一工作树在 `worktrees` 和 `outside` 各出现一次。

保留引用记录符合书签恢复需求。项目视图又把所有保留记录当作可选工作树，同时渲染区外目录列表。这里只验证了显示重复，未证明区外操作实际能执行。

**建议**　将历史引用和当前可选工作树分开。区外工作树只显示一次，保留书签及重新添加工作区的提示。

[project.rs L117–134](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/src-tauri/src/app/project.rs#L117-L134) · [catalog.rs L713–743](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/src-tauri/src/adapters/sqlite/catalog.rs#L713-L743) · [Worktrees.tsx L22–46](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/ui/src/features/projects/Worktrees.tsx#L22-L46) · [复现用例 extra_data.rs L44](src-tauri/tests/extra_data.rs#L44)

### 6　P2　时钟回拨后把上一次成功当作最新结果（原 05）

先运行成功，再将测试夹具的时钟回拨 60 秒并让同一任务启动失败。历史首条与展示的运行 ID 都仍指向上次成功，新的失败排到后面。实际系统时钟未改动。

过滤旧日志的逻辑依赖已经排好序的历史首条。数据库以 `started_ms DESC` 排序，时间校正会改变先后关系。

**建议**　为每次运行分配持久递增顺序，历史排序、裁剪和最新结果都用它。时间戳仅用于显示。

[tasks.rs L45–56](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/src-tauri/src/adapters/sqlite/tasks.rs#L45-L56) · [tasks.rs L140–150](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/src-tauri/src/adapters/sqlite/tasks.rs#L140-L150) · [task.rs L119–130](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/src-tauri/src/app/task.rs#L119-L130) · [复现用例 extra_tasks.rs L75](src-tauri/tests/extra_tasks.rs#L75)

### 7　P3　部分扫描覆盖“上次完整扫描”时间（原 16）

先完成一次扫描。推进测试时钟，使合成仓库的元数据不完整，再扫得到 `Partial`，但界面所用时间由 1800000000000 变为 1800000060003。

末次回调取消现已生效。另一个分支中，只要没取消就先记录时间，随后才区分部分和完整。

**建议**　仅在 `Complete` 时写入上次完整扫描时间，或为最近尝试和最后完整扫描各存一个时间。

[scan.rs L396–405](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/src-tauri/src/app/scan.rs#L396-L405) · [ScanPage.tsx L58–62](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/ui/src/features/projects/ScanPage.tsx#L58-L62) · [复现用例 extra_data.rs L124](src-tauri/tests/extra_data.rs#L124)

## 上轮 22 项逐项核对

表中“通过”指前轮的复现步骤已通过。另见编号对应上文 7 项扩展场景。

| 原编号 | 内容 | 原场景 | 核对依据 |
| --- | --- | --- | --- |
| 01 | 跨根删除的预览与实际范围 | 通过 · 另见 1 | 同一数据快照下预览和删除使用同一份范围，单列受影响书签。 [roots.rs L120–134](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/src-tauri/src/app/roots.rs#L120-L134) · [catalog.rs L179–193](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/src-tauri/src/domain/catalog.rs#L179-L193) |
| 02 | 保留手动添加的日期资料 | 通过 | 新写入记录保存手工标志。旧版没有来源的记录由迁移规则推断。 [0003_manual_materials.sql L7–23](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/src-tauri/migrations/0003_manual_materials.sql#L7-L23) · [materials.rs L189–202](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/src-tauri/src/adapters/sqlite/materials.rs#L189-L202) |
| 03 | 运行期间修改健康检查地址 | 通过 | 界面使用启动时的规则和运行版本。 [TaskSheet.tsx L37–62](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/ui/src/features/tasks/TaskSheet.tsx#L37-L62) · [run.rs L446–449](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/src-tauri/src/app/run.rs#L446-L449) |
| 04 | 旧刷新撤销新工作树 | 通过 | 按读取顺序丢弃过时的仓库状态更新。 [repository.rs L64–77](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/src-tauri/src/app/repository.rs#L64-L77) · [catalog.rs L533–546](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/src-tauri/src/adapters/sqlite/catalog.rs#L533-L546) |
| 05 | 启动失败混用成功日志 | 通过 · 另见 6 | 按最新历史 ID 过滤内存中的旧输出。 [task.rs L119–130](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/src-tauri/src/app/task.rs#L119-L130) |
| 06 | 写锁解除后任务仍无法删除 | 通过 | 重试写入，并在删除和退出前同步结束记录。 [run.rs L580–631](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/src-tauri/src/app/run.rs#L580-L631) · [task.rs L187–191](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/src-tauri/src/app/task.rs#L187-L191) |
| 07 | 保存默认选中的资料或任务 | 通过 · 另见 2 | 首次保存的两个原始断言均通过。 [BookmarkDialog.tsx L47–79](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/ui/src/features/resume/BookmarkDialog.tsx#L47-L79) |
| 08 | 主工作树与项目任务的目录判断 | 通过 | 前后端按同一主目录匹配，保留不同工作树的区分。 [bookmark.rs L309–322](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/src-tauri/src/app/bookmark.rs#L309-L322) · [selection.ts L72–82](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/ui/src/features/projects/selection.ts#L72-L82) |
| 09 | 迟到的关联确认污染另一项目 | 通过 | 换页后的回包不再重置新项目的选择。 [MaterialSheet.tsx L56–71](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/ui/src/features/materials/MaterialSheet.tsx#L56-L71) · [MaterialsTab.tsx L74–80](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/ui/src/features/materials/MaterialsTab.tsx#L74-L80) |
| 10 | 慢搜索回车命中旧结果 | 通过 | 旧数据不可选，回车与点击均核对当前查询。 [SearchBox.tsx L35–38](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/ui/src/features/search/SearchBox.tsx#L35-L38) · [SearchBox.tsx L66–71](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/ui/src/features/search/SearchBox.tsx#L66-L71) |
| 11 | 旧任务模板阻塞项目总览 | 通过 | 保留无法解释的旧任务，其他数据可正常加载。 [task.rs L115–130](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/src-tauri/src/domain/task.rs#L115-L130) · [upgrade.rs L97–120](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/src-tauri/tests/upgrade.rs#L97-L120) |
| 12 | 损坏的同级仓库阻断资料匹配 | 通过 | 移走整个 .git 和仅缺少 HEAD 两种路径都通过。 [material.rs L249–259](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/src-tauri/src/app/material.rs#L249-L259) · [material.rs L375–396](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/src-tauri/src/app/material.rs#L375-L396) |
| 13 | 样例覆盖同名项目的 Git 设置 | 通过 | 按样例根下的完整位置定位项目。 [mod.rs L158–179](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/src-tauri/src/sample/mod.rs#L158-L179) |
| 14 | 重叠工作区项目漏列 | 通过 · 另见 4 | 父根和子根都能列出带项目标记的同一子目录。 [scan.rs L407–425](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/src-tauri/src/app/scan.rs#L407-L425) · [workspaces.rs L230–256](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/src-tauri/tests/workspaces.rs#L230-L256) |
| 15 | 新加次根时未更新主项目工作树 | 通过 · 另见 5 | 添加跨根工作树后无需第二次手动刷新。 [scan.rs L478–527](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/src-tauri/src/app/scan.rs#L478-L527) |
| 16 | 最后一次进度通知取消 | 通过 · 另见 7 | 末次回调取消返回 Cancelled，不记录本轮完成时间。 [discover.rs L170–175](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/src-tauri/src/adapters/fs/discover.rs#L170-L175) · [scan.rs L396–405](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/src-tauri/src/app/scan.rs#L396-L405) |
| 17 | 移除索引但保留文件时重复计数 | 通过 | 按原始路径归并，保留暂存和未跟踪两种状态。 [parse.rs L77–131](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/src-tauri/src/adapters/git/parse.rs#L77-L131) |
| 18 | 未跟踪目录被计作一个文件 | 通过 | 优先逐文件列出。触发上限后另计未展开目录。 [cli.rs L335–348](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/src-tauri/src/adapters/git/cli.rs#L335-L348) · [compare.rs L372–388](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/src-tauri/src/app/compare.rs#L372-L388) |
| 19 | 资料升级为项目后仍有自动候选 | 通过 · 另见 3 | 顺序扫描能撤销过期自动候选。 [catalog.rs L507–514](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/src-tauri/src/adapters/sqlite/catalog.rs#L507-L514) · [materials.rs L189–202](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/src-tauri/src/adapters/sqlite/materials.rs#L189-L202) |
| 20 | 示例命令同名项目歧义 | 通过 | 相对路径优先，非唯一短名返回错误。 [scan.rs L134–180](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/src-tauri/examples/scan.rs#L134-L180) |
| 21 | 拒绝新版数据库前改写 WAL | 通过 | 先检查受支持的版本再配置连接。 [mod.rs L98–111](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/src-tauri/src/adapters/sqlite/mod.rs#L98-L111) |
| 22 | 负数数据库版本引发异常 | 通过 | 使用可失败的整数转换并验证上界。 [migrate.rs L17–32](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/src-tauri/src/adapters/sqlite/migrate.rs#L17-L32) |

## 独立复测证据

| 范围 | 本次结果 | 记录 |
| --- | --- | --- |
| Rust 默认特性，Windows | 174 项通过，1 个由其他用例启动的辅助入口标为忽略 | [核心](evidence/core.txt) |
| 前端常规用例 | 104 项通过 | [Vitest](evidence/vitest.txt) |
| 数据库契约 | 15 项通过 | [Python](evidence/contract.txt) |
| 原回归用例 | Windows Rust 24 项和界面 5 项全部通过 | [Rust](evidence/review.txt) · [界面](evidence/ui-review.txt) |
| 类型检查和生产构建 | TypeScript 与 Vite 均通过，新增界面用例另做类型检查 | [构建](evidence/build.txt) |
| 新增 Rust 用例 | 两轮均为 5 个失败，第二轮用单线程排除测试间相互影响 | [首轮](evidence/extra-rs.txt) · [重复](evidence/extra-rs-repeat.txt) |
| 新增界面用例 | 两轮均为 3 个失败。使用现有 Desk 夹具和真实 React 组件控制响应次序 | [首轮](evidence/extra-ui.txt) · [重复](evidence/extra-ui-repeat.txt) |

常规用例合计 293 项通过，连同原 29 个回归用例共 322 项通过。本轮新加的 8 个断言单独统计。用例为针对性设计，不能用通过比例估计产品可靠性。

- 原复审目录与 `db68231` 中的版本一致，六份原测试逐份比对通过。已检查 [运行脚本](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/tests/review.mjs) 和 [CI](https://github.com/FLAMINGOFF/DevDock/blob/233cddc3fe3bb34e80ba8f9fd017f35e5a27aa6b/.github/workflows/ci.yml)，脚本复制原文件，设置命令行样例路径并核对通过数量。Windows 运行 24 个 Rust 用例，Linux 略过 1 个 Windows 专属情形。未见通过删减原回归断言使其变绿。
- 另行确认仅 IPv6 服务就绪测试通过，生成类型的行尾空格检查通过。数据库 v3 对旧资料来源按已有字段推断，缺失原始来源的历史数据库仍有不可区分的情况。
- [GitHub CI](https://github.com/FLAMINGOFF/DevDock/actions/runs/51091772231) 的数据库、界面、两平台核心、两平台桌面和 Windows 安装包检查均通过。[性能测量](https://github.com/FLAMINGOFF/DevDock/actions/runs/51091772059)也已成功结束，合计 8 项绿色检查。桌面端到端和安装包依据远端记录，本机没有安装应用，也未重新执行图形桌面全流程。测量任务结束本身不能证明冷启动指标达到目标。
- 本机使用独立 Rust 1.97.0、Git 2.56.0、Node 24、Windows x64 环境，Rust 依赖按锁文件校验后离线执行。前端依赖按锁文件完整性校验并解包，未执行安装脚本。日志中本机路径已替换。

## 贡献者与操作范围

[GitHub 核对快照](evidence/verification.json) 显示 PR 开放，未合并，自动合并关闭。含匿名贡献者查询仅返回 **FLAMINGOFF**，账号 ID 为 117170753。截至 `233cddc` 的 95 次 PR 提交已逐条比对 GitHub 作者、提交者及 Git 本地历史，全部为 FLAMINGOFF，未发现共同作者。签名核验中 94 次为 `unknown_key`，1 次为 `unsigned`。账号归属与签名验证是两件事，本结论只涵盖快照里的提交。

[复测步骤与文件位置](复测说明.md) · 修复后优先重跑新增的 8 个用例，再复核原有 29 个和常规测试。
