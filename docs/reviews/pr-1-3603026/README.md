# DevDock PR #1 复审

**建议暂缓合并。** 先修复 4 项影响用户判断或已保存状态的问题，再用附带的回归用例验证。数据损失的复现范围是 DevDock 的记录和关联，未观察到用户磁盘上的源文件或工作树目录被删除。

[PR #1](https://github.com/FLAMINGOFF/DevDock/pull/1) · [审查版本 3603026](https://github.com/FLAMINGOFF/DevDock/tree/36030261ce46b95a7503cedf59c1c1c6627da521) · [基线 a77322f](https://github.com/FLAMINGOFF/DevDock/tree/a77322f11d9123c6f3c05081cb0c95b2e49b1617) · 2026-12-22

比较范围覆盖 194 个变更文件，新增 38,530 行，删除 45 行。重点核对扫描和刷新、资料与书签、Git 工作树、SQLite 升级、任务状态与日志、前端交互、测试及 Windows 安装流程。复审以功能正确性、状态一致性和交付证据为主。

[复测说明](复测说明.md) · [Rust 回归用例](src-tauri/tests/) · [界面回归用例](ui/src/test/) · [测试证据](evidence/)

本目录记录了提交 `3603026` 的审查结果。下文的提交数、检查结果和签名状态均截至该版本。新增用例保留在本目录中，按复测说明复制后运行。

## 合并前优先处理

| 编号 | 用户看到的现象 | 修复后应满足的条件 |
| --- | --- | --- |
| 01 | 移除工作区时四项预览全是 0，其他项目的确认关联和书签定位仍被清除 | 预览准确列出会丢失的关系与会失去资料定位的书签 |
| 02 | 手动添加带日期的资料，重扫后消失 | 手工选择在重扫和重启后都保留 |
| 03 | 只检查过旧路径，新路径也显示“符合” | 状态、检查路径和工作目录都取自本次运行 |
| 04 | 新扫描已登记两棵工作树，旧刷新结束后索引只剩一棵 | 较旧的结果不能清理新结果 |

## 提交归属与仓库状态

- 复核时 PR 为 `open`，`merged=false`。GitHub [贡献者接口](https://api.github.com/repos/FLAMINGOFF/DevDock/contributors?anon=1) 含匿名项查询仅返回 **FLAMINGOFF**，账号 ID 为 `117170753`。该列表反映已入库记录，另行核对了 PR 的未合并提交。
- [PR 的 78 次提交](https://github.com/FLAMINGOFF/DevDock/pull/1/commits) 的 GitHub author 与 committer 全部映射到该账号，未检出 `Co-authored-by`。本次也通过 Git 核对了 1 次基线提交和 78 次新增提交，作者和提交者使用相同的 FLAMINGOFF noreply 地址。
- 78 次 PR 提交的签名核验结果均为 `verified=false`、`unknown_key`。按 [GitHub 字段定义](https://docs.github.com/en/rest/commits/commits)，GitHub 未识别签名公钥。它不增加贡献者，也不能证明由账号本人持钥签署。此结论止于本次快照，后续推送与合并产生的新提交需要单独核对。
- [GitHub 快照](evidence/github.json) 包含逐条提交 SHA、账号 ID、签名状态和检查链接，不含登录凭据。

## 复测结果

| 证据 | 结果 | 说明 |
| --- | --- | --- |
| [Windows Rust 核心](evidence/core.txt) | 128 通过，1 个辅助入口忽略 | 使用锁定依赖，默认特性。沙箱首次执行受 Git 子进程、目录联接与进程查询限制，表中为 Windows 独立临时目录完整重跑的结果 |
| [界面原有测试](evidence/vitest.txt) | 77 通过 | 12 个测试文件，独立于补充用例 |
| [数据库契约](evidence/contract.txt) | 14 通过 | 包括升级后 SQL 层验证 |
| [类型检查和构建](evidence/build.txt) | 通过 | 前端 TypeScript、Vite 生产构建，附加测试也通过类型检查 |
| [补充 Rust 回归](evidence/rust-review.txt) | 24 项中 6 通过、18 失败 | 含上轮 15 个场景、2 个对照、损坏仓库变体、资料和任务及数据库升级 |
| [补充界面回归](evidence/ui-review.txt) | 5 项均复现 | 使用项目自带的 Desk 模拟桌面接口，运行真实 React 组件，控制响应顺序 |
| [GitHub CI](https://github.com/FLAMINGOFF/DevDock/actions/runs/51036302963) 与 [性能测量](https://github.com/FLAMINGOFF/DevDock/actions/runs/51036302737) | 同一 SHA 的 8 项检查均成功 | 逐项核对任务、步骤与产物，Windows 和 Linux 桌面端流程依据 CI 记录 |

原有测试合计 **219 项通过**。补充用例专门选择容易出错的路径，共 29 项，6 项通过、23 项失败。默认资料和任务书签两个用例共享同一原因，归并为 **22 项发现**。这些数字不能推算产品的整体失败率。

### 上轮 15 项的变化

- **已通过且有对应代码修复的 3 项**　旧工作树位置被其他仓库占用、分离 Git 元数据、Windows 目录仅改大小写。详见 [access.rs L82–95](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/src-tauri/src/app/access.rs#L82-L95) · [repository.rs L90–129](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/src-tauri/src/app/repository.rs#L90-L129) · [access.rs L154–172](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/src-tauri/src/app/access.rs#L154-L172)。
- **部分修复的 1 项**　同级项目移走整个 `.git` 的旧用例通过。保留目录但缺少 `.git/HEAD` 的新用例仍失败，见第 12 项。
- **原步骤仍失败的 11 项**　见第 04、13–22 项。第 13 项限定在复用同一数据库，第 20 项限定在示例命令行。

## 逐项审查与修复建议

P1 建议合并前优先修复。P2 涉及常用功能或明确可复现的边界问题。P3 主要涉及示例工具和异常数据库。每项链接指向本次审查的固定提交，回归代码在本目录中保留了仓库相对路径。

### 01　P1　移除工作区时漏报其他项目的资料和书签变化

项目在 A，已确认的报告和书签引用的 `plans/file.md` 在 B。移除 B 时，预览给出的项目、任务、书签、关联四个计数全是 0。确认后，A 的关联从 1 变成 0，书签仍在，文件字段变成 `None`。磁盘文件未受影响。

**建议修复**　预览和删除共用同一份影响清单，先排除可以改归其他工作区的目录，再按项目 ID 和资料 ID 的并集去重。单列保留书签但清除资料定位的数量。

**定位**　[roots.rs L116–145](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/src-tauri/src/app/roots.rs#L116-L145) · [catalog.rs L412–428](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/src-tauri/src/adapters/sqlite/catalog.rs#L412-L428) · [RemoveRoot.tsx L42–49](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/ui/src/features/projects/RemoveRoot.tsx#L42-L49)

**回归用例**　[review_material.rs L10](src-tauri/tests/review_material.rs#L10)

### 02　P1　手工添加的资料会在重扫后消失

空仓库 App 旁边新建 `App-backup-20261222`。手工添加，暂时不选版本，列表中出现一条待确认项。重扫没有报告错误，列表却变空。日期产生了非空的版本提示，清理逻辑据此把它当作自动建议删除。

**建议修复**　单独保存来源或用户保留标志。自动清理只撤销本轮已核验失败的自动建议，覆盖带日期、短号和普通名称三种手工资料。

**定位**　[material.rs L125–134](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/src-tauri/src/app/material.rs#L125-L134) · [materials.rs L141–168](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/src-tauri/src/adapters/sqlite/materials.rs#L141-L168) · [material.rs L242–245](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/src-tauri/src/domain/material.rs#L242-L245)

**回归用例**　[review_material.rs L51](src-tauri/tests/review_material.rs#L51)

### 03　P1　运行中的服务把旧检查结果标在新地址上

服务第 1 版检查 `/health` 已通过。进程未重启，把模板改成第 2 版 `/other`。组件实际显示 `GET /other 符合`，后台仍按启动时复制的旧规则检查。组件测试模拟了两个版本，后端代码核对了规则的取值时点。

**建议修复**　在运行对象中保留目录、任务类型和检查规则快照。模板版本与运行版本不同时标明“下次启动生效”。旧结果只能显示在实际检查过的地址旁。

**定位**　[TaskSheet.tsx L46–52](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/ui/src/features/tasks/TaskSheet.tsx#L46-L52) · [TaskSheet.tsx L110–112](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/ui/src/features/tasks/TaskSheet.tsx#L110-L112) · [run.rs L443–447](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/src-tauri/src/app/run.rs#L443-L447)

**回归用例**　[flows.review.test.tsx L15](ui/src/test/flows.review.test.tsx#L15)

### 04　P1　旧刷新会撤销新扫描刚登记的工作树

单项目刷新读取一棵工作树后暂停。新建链接工作树并完成工作区扫描，索引可见两棵。放行旧刷新后只剩一棵。旧结果的清理步骤没有受到新扫描的代数约束。丢失的是索引记录，磁盘上的目录仍在。

**建议修复**　对同一仓库的刷新、扫描和重新许可使用统一序号。事务内先核对序号，再更新、清理和发布，过期批次不得清理。

**定位**　[repository.rs L28–48](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/src-tauri/src/app/repository.rs#L28-L48) · [catalog.rs L572](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/src-tauri/src/adapters/sqlite/catalog.rs#L572) · [catalog.rs L641–657](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/src-tauri/src/adapters/sqlite/catalog.rs#L641-L657)

**回归用例**　[review_m0.rs L151](src-tauri/tests/review_m0.rs#L151)

### 05　P2　再次启动失败时展示上次成功的日志

同一任务先运行成功并输出“全部通过”。下一次工具文件无法启动。历史最新记录是 `LaunchFailed`，任务面板返回的运行 ID 却属于上一次成功。界面按最新历史展示结论，按旧运行 ID 读取日志。

**建议修复**　将摘要和日志绑定同一运行 ID。新一次启动失败且没有输出时，明确显示无日志，旧日志只放在对应的历史记录里。

**定位**　[launch.rs L334–349](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/src-tauri/src/app/launch.rs#L334-L349) · [task.rs L116–125](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/src-tauri/src/app/task.rs#L116-L125) · [TaskSheet.tsx L55–64](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/ui/src/features/tasks/TaskSheet.tsx#L55-L64)

**回归用例**　[review_run.rs L62](src-tauri/tests/review_run.rs#L62)

### 06　P2　短暂写锁解除后，已停止的任务仍无法删除

任务结束时由第二个 SQLite 连接短暂持有写锁。放锁后活动任务列表为空，历史记录的结束时间仍为空，删除返回 `RunActive`。再次启动同一任务前才会尝试补写。

**建议修复**　为未写入的结束结果安排重试。在删除任务或移除工作区前先同步待写记录，失败时提示历史尚未保存，避免误报仍在运行。

**定位**　[run.rs L511–521](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/src-tauri/src/app/run.rs#L511-L521) · [run.rs L548–561](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/src-tauri/src/app/run.rs#L548-L561) · [launch.rs L301–303](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/src-tauri/src/app/launch.rs#L301-L303) · [tasks.rs L211–219](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/src-tauri/src/adapters/sqlite/tasks.rs#L211-L219)

**回归用例**　[review_run.rs L95](src-tauri/tests/review_run.rs#L95)

### 07　P2　直接保存当前选中的资料或任务，书签缺少对应 ID

默认第一份资料或任务已高亮。直接“保存位置”，两个独立用例分别收到 `materialId: null` 和 `taskId: null`。页面通过回退规则选中首项，书签对话框仅读取显式点选的 ID。

**建议修复**　页面与保存对话框共用实际选中项。在弹窗展示将保存的对象，允许主动取消。测试首项、筛选变更和重启恢复。

**定位**　[BookmarkDialog.tsx L32–51](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/ui/src/features/resume/BookmarkDialog.tsx#L32-L51) · [MaterialsTab.tsx L40–43](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/ui/src/features/materials/MaterialsTab.tsx#L40-L43) · [TasksTab.tsx L47–50](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/ui/src/features/tasks/TasksTab.tsx#L47-L50)

**回归用例**　[flows.review.test.tsx L42](ui/src/test/flows.review.test.tsx#L42)

### 08　P2　给现有项目允许 Git 查询后，原任务无法随主目录保存

许可 Git 前先在项目目录创建任务，此时工作树 ID 为空。许可后选择同一目录的主工作树并附带该任务保存书签，核心报“任务绑定的目录和要保存的目录不同”。前端按显示路径判断，后端比较可空 ID。

**建议修复**　统一按复核后的项目和目录身份判断，显式处理主目录与默认目录等价的情况。不同的链接工作树仍要拒绝混用。

**定位**　[BookmarkDialog.tsx L35–51](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/ui/src/features/resume/BookmarkDialog.tsx#L35-L51) · [bookmark.rs L154–164](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/src-tauri/src/app/bookmark.rs#L154-L164)

**回归用例**　[review_material.rs L80](src-tauri/tests/review_material.rs#L80)

### 09　P2　确认资料的迟到回包改变了另一个项目的选中项

在项目 A 确认关联，响应返回前切至 B，打开第二轮报告。A 返回成功后，B 的标题从“草地第二轮”变为“草地第一轮”。复现证明了选中项改变，未发现这一步把 B 的数据库关联改写。

**建议修复**　异步回调带上项目 ID 与选择时的资料 ID，仅在当前视图仍匹配时更新选择。失效响应只更新其来源项目的数据缓存。

**定位**　[MaterialSheet.tsx L47–61](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/ui/src/features/materials/MaterialSheet.tsx#L47-L61) · [navigation.tsx L79–84](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/ui/src/app/navigation.tsx#L79-L84) · [MaterialsTab.tsx L40–43](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/ui/src/features/materials/MaterialsTab.tsx#L40-L43)

**回归用例**　[navigation.review.test.tsx L6](ui/src/test/navigation.review.test.tsx#L6)

### 10　P2　新搜索结果未到，回车打开了旧项目

先搜索 Harbor，改为 Meadow，在第二次查询等待期间按回车，组件向后端发出了打开 `harbor` 的请求。旧结果作为占位内容仍能被选中。

**建议修复**　只允许输入文字、当前查询和结果一致且下拉框展开时提交选择。占位结果禁用键盘与鼠标选择，覆盖 Esc 后回车。

**定位**　[SearchBox.tsx L25–32](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/ui/src/features/search/SearchBox.tsx#L25-L32) · [SearchBox.tsx L58–71](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/ui/src/features/search/SearchBox.tsx#L58-L71)

**回归用例**　[flows.review.test.tsx L61](ui/src/test/flows.review.test.tsx#L61)

### 11　P2　一条旧任务模板使整个项目总览无法加载

按仓库 v1 契约测试构造含 `spec_json = {}` 的任务。升级后请求总览返回 `StoreFailed`，错误指向 `spec_json`。同一数据结构移除该条任务后正常。该形状得到 v1 SQL 允许，未确认真实用户库中有此数据。

**建议修复**　增加经过 Rust 应用层的迁移测试。对不能迁移的单条任务保留原值并提示修复，阻止执行该项，允许其他项目和书签正常加载。

**定位**　[test_schema.py L24–34](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/tests/test_schema.py#L24-L34) · [tasks.rs L247–255](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/src-tauri/src/adapters/sqlite/tasks.rs#L247-L255) · [catalog.rs L90–100](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/src-tauri/src/adapters/sqlite/catalog.rs#L90-L100)

**回归用例**　[review_upgrade.rs L6](src-tauri/tests/review_upgrade.rs#L6)

### 12　P2　损坏仓库仍会阻塞同级健康项目的资料更新

上轮移走整个 `.git` 的场景已通过。进一步仅移走临时仓库 Other 的 `.git/HEAD`，保留 `.git` 目录。两个项目均有匹配资料，扫描返回 `NotARepository`，正常项目 App 应有的 1 份资料也变成 0 份。

**建议修复**　只对本轮核验成功的仓库解析版本。将单个仓库的解析错误记入其自身的问题列表，保留失败项目旧证据并提交其他项目的正常结果。

**定位**　[material.rs L222–241](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/src-tauri/src/app/material.rs#L222-L241) · [material.rs L312–326](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/src-tauri/src/app/material.rs#L312-L326) · [material.rs L346–352](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/src-tauri/src/app/material.rs#L346-L352)

**回归用例**　[review_m0.rs L366](src-tauri/tests/review_m0.rs#L366)

### 13　P2　复用数据库注册样例会覆盖同名项目的 Git 偏好

复用已有数据库，先对真实的 `HarborAPI` 拒绝 Git 查询，再在另一根中注册同名样例。原项目设置由 `Denied` 变为 `Allowed`。示例命令的 `--data` 允许复用库。桌面“打开样例”另开样例库，本次没有在默认桌面路径复现这一项。

**建议修复**　只允许本次创建的样例根、已核实的完整路径及项目 ID。样例使用独立数据库时也应维持这一约束。

**定位**　[mod.rs L158–171](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/src-tauri/src/sample/mod.rs#L158-L171) · [scan.rs L39–52](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/src-tauri/examples/scan.rs#L39-L52) · [desk.rs L130–145](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/src-tauri/src/desk.rs#L130-L145)

**回归用例**　[review_m0.rs L80](src-tauri/tests/review_m0.rs#L80)

### 14　P2　重叠工作区的子根扫描成功却返回空项目列表

依次扫描 `work` 和 `work/team`，两者都覆盖 `work/team/App/go.mod`。子根报告为 `Complete` 且项目数为 0。项目仍在父根全局索引中，但报告按首次登记的 `root_id` 过滤掉它。

**建议修复**　区分项目身份和根的可见范围，按本轮发现的规范路径关联 ID，或明确提示重复根。不要复制项目和用户设置。

**定位**　[scan.rs L467–475](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/src-tauri/src/app/scan.rs#L467-L475) · [catalog.rs L469–471](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/src-tauri/src/adapters/sqlite/catalog.rs#L469-L471)

**回归用例**　[review_m0.rs L180](src-tauri/tests/review_m0.rs#L180)

### 15　P2　新增跨根工作树后，需要额外刷新主项目

主仓库在 A，链接工作树在 B。先允许 A，再添加并单独扫描 B，扫描完成后主项目仍只显示 1 棵工作树，预期为 2 棵。分组已识别真正的所有者，核验队列却只包含本轮主项目。

**建议修复**　发现跨根链接时将已许可的所有者加入本轮核验队列，并在 B 的结果里展示指向 A 的对应关系。

**定位**　[scan.rs L285–304](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/src-tauri/src/app/scan.rs#L285-L304) · [scan.rs L433–463](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/src-tauri/src/app/scan.rs#L433-L463)

**回归用例**　[review_m0.rs L196](src-tauri/tests/review_m0.rs#L196)

### 16　P2　最后一次进度通知中取消仍会被标记为完成

空根扫描在最后一次进度回调中取消。结果仍为 `Complete`，代码会调用 `finish_scan` 更新完成时间。

**建议修复**　把取消令牌传至资料解析内层，在写入最终状态之前重新检查。取消时保留已核实项目，跳过完成时间更新。

**定位**　[scan.rs L331–357](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/src-tauri/src/app/scan.rs#L331-L357)

**回归用例**　[review_m0.rs L216](src-tauri/tests/review_m0.rs#L216)

### 17　P2　从索引移除但保留在本地的文件重复计数

提交 a.txt，再运行 git rm --cached a.txt，保留工作区文件且不忽略它。Git 输出一条已暂存删除及一条未跟踪记录。当前逐记录计算得到 2 行，实际只有 1 条路径。

**建议修复**　先按原始路径归并，再分别统计暂存和未跟踪状态。期望 files=1、staged=1、untracked=1。

**定位**　[compare.rs L363–376](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/src-tauri/src/app/compare.rs#L363-L376) · [design.md L54](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/docs/design.md#L54)

**回归用例**　[review_m0.rs L240](src-tauri/tests/review_m0.rs#L240)

### 18　P2　未跟踪的新目录被当作一个文件

在一个新目录中创建两个未跟踪文件并读取 local_changes。--untracked-files=normal 返回目录项 new/，界面只能收到一个未跟踪项目，无法展示两个文件路径。

**建议修复**　按文件展示时使用 all 并保留结果上限。若要折叠大目录，单独建模目录，明确标出文件数未知。

**定位**　[cli.rs L315–323](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/src-tauri/src/adapters/git/cli.rs#L315-L323) · [compare.rs L370–376](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/src-tauri/src/app/compare.rs#L370-L376)

**回归用例**　[review_m0.rs L262](src-tauri/tests/review_m0.rs#L262)

### 19　P2　资料目录升级成项目后仍被当成待确认资料

先生成一条未确认候选，再在该目录添加 go.mod 并重扫。目录成为独立项目，旧候选仍在。扫描只把普通目录加入 checked，导致已经确定改为项目的目录没有进入候选清理。

**建议修复**　将本次核实为项目或工作树的目录加入重新判定范围，撤销无引用的过时候选。保留手工选择和书签并提示复核。

**定位**　[material.rs L234–246](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/src-tauri/src/app/material.rs#L234-L246) · [materials.rs L145–168](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/src-tauri/src/adapters/sqlite/materials.rs#L145-L168)

**回归用例**　[review_m0.rs L329](src-tauri/tests/review_m0.rs#L329)

### 20　P3　命令行的短名称同时匹配多个项目

在 `one/App` 和 `two/App` 各建一个仓库。示例命令 `--allow App` 成功并同时允许了两个同名项目，仅用末级目录名无法区分目标。这项涉及示例命令行。

**建议修复**　优先接受根相对路径或稳定 ID，只有短名唯一时才接受。歧义和无匹配应列出路径并明确返回错误。

**定位**　[scan.rs L54–64](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/src-tauri/examples/scan.rs#L54-L64)

**回归用例**　[review_m0.rs L59](src-tauri/tests/review_m0.rs#L59)

### 21　P3　拒绝新版数据库之前已经改写日志模式

建立 user_version=99、journal_mode=DELETE 的文件库，用 ProjectStore::open 打开。返回不支持的版本错误，但持久化日志模式变成 WAL。只调用 migrate::run 的内存测试没有经过真实打开路径。

**建议修复**　先做只读版本预检，确认支持后再应用持久化 PRAGMA。增加文件级测试。

**定位**　[mod.rs L92–93](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/src-tauri/src/adapters/sqlite/mod.rs#L92-L93) · [mod.rs L193–196](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/src-tauri/src/adapters/sqlite/mod.rs#L193-L196)

**回归用例**　[review_m0.rs L99](src-tauri/tests/review_m0.rs#L99)

### 22　P3　负数数据库版本触发越界异常

临时库将 PRAGMA user_version 设置为 -1，调用 ProjectStore::open。只校验了版本上限。负值转成 usize 后用于切片，触发 panic。

**建议修复**　把允许范围限定在 0..=supported，其他值返回结构化错误并保持原库不变。

**定位**　[migrate.rs L15–24](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/src-tauri/src/adapters/sqlite/migrate.rs#L15-L24)

**回归用例**　[review_m0.rs L114](src-tauri/tests/review_m0.rs#L114)

## 其他需要验证的行为

**仅 IPv6 的服务就绪检查。** 监听 `[::]` 时，当前地址列表会把 IPv4 回环地址放在 IPv6 之前，检查只取首项。如果服务只接受 IPv6，请验证是否会一直显示未就绪。建议在确认监听归属后，补充仅 IPv6 的真实服务用例。此项来自静态阅读，未计入 22 项复现。见 [run.rs L140–163](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/src-tauri/src/domain/run.rs#L140-L163) · [run.rs L572–582](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/src-tauri/src/app/run.rs#L572-L582)。

## 桌面交付与性能

1. [安装包检查](https://github.com/FLAMINGOFF/DevDock/actions/runs/51036302963/job/157572884745) 已成功，产物列表中有 [DevDock_0.1.0_x64-setup.exe](https://github.com/FLAMINGOFF/DevDock/actions/runs/51036302963/artifacts/17538122308)。[installer.mjs L24–61](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/tests/desktop/installer.mjs#L24-L61) 覆盖静默安装、首页、退出、覆盖安装、卸载和数据文件保留。此次复审未在本机安装程序或重跑图形桌面流程。
2. [性能记录](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/docs/results.md#性能) 给出的 30 次热启动 P95 为 501 ms，冷启动 P95 为 **7,962 ms**，超过设计中的 1,000 ms 目标。文档明确标注测试版本为 `da9a161`。最新提交的测量任务成功，只能确认测量执行完成。没有取得同版本原始数值，不能把文档旧数字当作最新提交的实测或达标证明。见 [design.md L325–334](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/docs/design.md#L325-L334) · [results.md L43–65](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/docs/results.md#L43-L65) · [measure.mjs L247–263](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/tests/desktop/measure.mjs#L247-L263)。
3. 复审核对了本次 CI 流程，未独立复核多台机器上的重复测试次数。另见[仓库列出的测试空白](https://github.com/FLAMINGOFF/DevDock/blob/36030261ce46b95a7503cedf59c1c1c6627da521/docs/results.md#没有测到的部分)，包括 Windows 10、高分屏、中文输入法和网络盘。
4. `git diff --check` 在生成的 `ui/src/bridge/types.ts` 中报告行末空格。建议调整生成器，在重新生成后检查。此项不影响本次构建，未计入功能发现。

## 建议的复验顺序

先固定 01–04 的回归用例，再处理日志对应关系、结束记录和书签状态。涉及迁移或自动清理时，使用升级前后的临时数据库验证用户保存的记录。最后在修复后的同一个 SHA 上重新运行原有与补充测试，并再次检查作者、提交者、共同作者和签名状态。可按[复测说明](复测说明.md)运行。

所有补充测试均使用合成数据或模拟接口。
