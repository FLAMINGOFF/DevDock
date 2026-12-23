// 由 src-tauri/src/bindings.rs 生成，请不要手工修改。

export type AccessOutcome = {
/**
 * 仓库最终归属的项目。许可的目录若是另一个项目的工作树，会归入那个项目。
 */
projectId: ProjectId,
/**
 * 许可已保存，但暂时读不到仓库时的原因。
 */
issue: AppError | null, };

export type AppError = { code: ErrorCode, message: string,
/**
 * 不改变输入、直接重试是否可能成功。
 */
retryable: boolean, context: Record<string, unknown>, };

/**
 * 暂时不能启动的原因。
 */
export type Blocker = { "kind": "running", runId: RunId, } | { "kind": "notBuilt", path: string, } | { "kind": "unknownTool", name: string,
/**
 * 在 PATH 里找到的程序。
 */
found: string | null, } | { "kind": "portBusy", port: number, occupant: Occupant,
/**
 * 可以改用的空闲端口。
 */
suggestion: number | null, };

export type BookmarkDraft = {
/**
 * 更新已有书签时传入它的编号。
 */
id: BookmarkId | null, projectId: ProjectId, worktreeId: WorktreeId | null, materialId: MaterialId | null,
/**
 * 资料目录内的文件，`/` 分隔。
 */
file: string | null,
/**
 * 与书签绑定同一个目录的任务。
 */
taskId: TaskId | null, note: string, };

export type BookmarkId = string;

export type BookmarkView = { id: BookmarkId, projectId: ProjectId, worktreeId: WorktreeId | null,
/**
 * 保存时的工作目录。
 */
directory: string, materialId: MaterialId | null,
/**
 * 保存时的资料目录名。
 */
material: string | null, file: string | null, taskId: TaskId | null,
/**
 * 任务现在的名称。
 */
task: string | null, head: Oid | null, note: string, savedMs: number,
/**
 * 这一版内容的指纹，更新时原样传回。
 */
seen: Fingerprint, };

/**
 * 保存过、但现在不能使用的模板，例如来自早期的草案。用户保存新的内容之前，原文一直留在数据库里。
 */
export type BrokenSpec = { reason: string,
/**
 * 原文，供用户照着重新填写。
 */
stored: string, };

export type Change = { "kind": "catalog" } | { "kind": "project", projectId: ProjectId, } | { "kind": "worktree", projectId: ProjectId, worktreeId: WorktreeId, } | { "kind": "tasks", projectId: ProjectId, } | { "kind": "scan", rootId: RootId, running: boolean, };

export type ChangeKind = "modified" | "typeChanged" | "added" | "deleted" | "renamed" | "copied";

export type CommitInfo = { oid: Oid,
/**
 * Git 给出的唯一缩写。短号冲突时会自动变长。
 */
short: string, committedMs: number, subject: string, };

/**
 * 两个已提交快照的差异。`from` 和 `to` 是固定下来的提交，翻页时应传回它们。
 */
export type Comparison = { from: CommitInfo, to: CommitInfo,
/**
 * `to` 独有的提交数。
 */
ahead: number,
/**
 * `from` 独有的提交数。
 */
behind: number, totals: DiffTotals, files: Array<FileChange>,
/**
 * 下一页的起点。为空表示已经列完。
 */
next: number | null, };

export type Completeness = "complete" | "partial" | "cancelled";

export type DiffTotals = { files: number, added: number, deleted: number,
/**
 * 没有行数统计的二进制文件。
 */
binary: number, };

export type DirectoryCheck = { saved: string, current: string, presence: Presence,
/**
 * 不在任何工作区里，例如所在的工作区已经移除。重新添加之后才能读取。
 */
outside: boolean, };

export type EntryKind = "file" | "folder" | "link";

export type ErrorCode = "ACCESS_DENIED" | "OUT_OF_SCOPE" | "PATH_MISSING" | "GIT_NOT_ALLOWED" | "GIT_MISSING" | "GIT_UNSUPPORTED" | "GIT_UNTRUSTED" | "GIT_TIMEOUT" | "GIT_FAILED" | "GIT_TOO_LARGE" | "NOT_A_REPOSITORY" | "NO_COMMITS" | "REPO_CHANGED" | "AMBIGUOUS_REV" | "UNKNOWN_REV" | "STALE" | "NOT_FOUND" | "INVALID_INPUT" | "CANCELLED" | "EDITOR_NOT_SET" | "WATCH_FAILED" | "PROGRAM_MISSING" | "LAUNCH_FAILED" | "PORT_BUSY" | "PLAN_CHANGED" | "RUN_ACTIVE" | "RUN_FINISHED" | "SERVICE_EXITED" | "STORE_FAILED" | "INTERNAL";

export type FileChange = { path: string, oldPath: string | null,
/**
 * 二进制文件没有行数。
 */
lines: LineCount | null, };

/**
 * 一份预览内容的指纹。用户确认时原样传回，和那一刻的内容比较，不同就要重新核对。
 *
 * 只在同一次运行里可以比较，不写入数据文件。
 */
export type Fingerprint = string;

export type FolderEntry = { name: string, kind: EntryKind, size: number, modifiedMs: number | null,
/**
 * 扩展名像文本文件，可以尝试预览。
 */
text: boolean, };

/**
 * 是否允许运行只读 Git 查询。
 */
export type GitAccess = "ask" | "allowed" | "denied";

export type GitTool = {
/**
 * 正在使用的程序。没有找到时为空。
 */
program: string | null,
/**
 * 由用户指定，而不是自动找到的。
 */
custom: boolean, version: string | null,
/**
 * 不能使用的原因。
 */
issue: AppError | null, };

export type Health = { "state": "waiting" } | { "state": "passed" } | { "state": "failed", reason: string, };

/**
 * 属于这个仓库，但仍登记在另一个项目里的工作树。那个项目有自己的记录，要由用户处理。
 */
export type HeldWorktree = { path: string, projectId: ProjectId, project: string, };

export type HitKind = "project" | "worktree" | "material" | "file";

export type Issue = {
/**
 * 相对根的路径，根自身为空串。
 */
rel: string, code: ErrorCode, message: string, };

export type KnownCommits = { known: number, total: number, };

export type LineCount = { added: number, deleted: number, };

/**
 * 用户做决定时界面上显示的内容。写入前会再次比对，防止覆盖已经变化的记录。
 */
export type LinkSeen = { state: LinkState, oid: Oid | null, };

export type LinkState = "candidate" | "confirmed" | "ignored";

export type LinkedFolder = { rel: string,
/**
 * 它归入的项目。
 */
projectId: ProjectId, };

export type LocalChange = { kind: ChangeKind,
/**
 * 二进制文件或仅权限变化时为空。
 */
lines: LineCount | null, };

/**
 * 某个工作树尚未提交的改动。
 */
export type LocalChanges = { worktreeId: WorktreeId, head: Oid | null, branch: string | null, checkedMs: number, summary: LocalSummary, files: Array<LocalFile>,
/**
 * 条目太多，只列出了前一部分。
 */
truncated: boolean, };

export type LocalFile = { path: string, oldPath: string | null, staged: LocalChange | null, unstaged: LocalChange | null, untracked: boolean, conflicted: boolean,
/**
 * 这是一个目录，里面的文件没有逐个列出。
 */
folder: boolean, };

/**
 * 同一个文件可以同时出现在暂存、未暂存和未跟踪里，`files` 按路径去重。
 */
export type LocalSummary = { files: number, staged: number, unstaged: number, untracked: number, conflicted: number,
/**
 * 没有逐个列出文件的未跟踪目录。里面有多少文件不清楚，所以不计入前面各项。
 */
untrackedFolders: number, };

/**
 * 从某个序号之后读到的一批输出。
 */
export type LogBatch = { lines: Array<LogLine>,
/**
 * 还没有换行的输出，例如进度。下一批会整体替换它们。
 */
open: Array<LogLine>,
/**
 * 这一批之前，因为来不及读取而被挤掉的行数。
 */
missed: number,
/**
 * 下次从这个序号之后继续。
 */
last: number,
/**
 * 后面还有已经收到的行。
 */
more: boolean, };

export type LogLine = {
/**
 * 从 1 开始连续编号。
 */
seq: number, stream: LogStream, text: string,
/**
 * 原来的行更长，这里只有开头。
 */
cut: boolean, };

export type LogStream = "stdout" | "stderr";

export type Marker = "git" | "go" | "node" | "rust" | "python" | "java" | "dotnet" | "cpp" | "php" | "ruby" | "web" | "docs";

export type MaterialCheck = { savedPath: string, currentPath: string, presence: Presence, state: LinkState, savedOid: Oid | null, currentOid: Oid | null,
/**
 * 书签指定的文件是否还在。没有指定文件时为空。
 */
filePresent: boolean | null, };

/**
 * 一份资料的匹配依据和文件清单。
 */
export type MaterialDetail = { material: MaterialView,
/**
 * 目录名里的短号，可能不止一个。手工添加且名称不含短号时为空。
 */
hints: Array<string>,
/**
 * 用目录名里的短号重新解析的结果。
 */
resolution: Resolution | null,
/**
 * 短号可能对应的提交，以及资料当前关联的提交。
 */
commits: Array<CommitInfo>, entries: Array<FolderEntry>, entriesTruncated: boolean,
/**
 * 暂时读不到仓库的原因。
 */
issue: AppError | null, };

export type MaterialId = string;

export type MaterialView = { id: MaterialId, folder: string, path: string,
/**
 * 从文件名得到的报告标题。没有明显的报告时为空。
 */
title: string | null, label: string | null, round: number | null,
/**
 * 目录名中的原始短号。手工添加的资料为空串。
 */
hint: string, oid: Oid | null, state: LinkState, presence: Presence, files: number,
/**
 * 第一层文件中最近的修改时间。
 */
modifiedMs: number | null,
/**
 * 由用户手工添加，或者由用户指定过位置。其余的是扫描给出的建议。
 */
manual: boolean,
/**
 * 目录后来登记成了项目或工作树。关联仍然有效，但需要用户复核。
 */
registered: RegisteredAs | null, };

export type MissingItem = { kind: MissingKind, projectId: ProjectId, displayPath: string, };

export type MissingKind = "project" | "worktree" | "material";

export type Occupant = { "by": "task", name: string, } | { "by": "program", name: string | null, } | { "by": "system" };

/**
 * 完整对象编号，40 位（SHA-1）或 64 位（SHA-256）小写十六进制。
 */
export type Oid = string;

export type OpenTarget = { "kind": "project", projectId: ProjectId, file: string | null, } | { "kind": "worktree", projectId: ProjectId, worktreeId: WorktreeId, file: string | null, } | { "kind": "material", projectId: ProjectId, materialId: MaterialId, file: string | null, };

export type Outcome = "succeeded" | "failed" | "stopped" | "interrupted";

export type Overview = {
/**
 * 生成快照时的变化序号。
 */
seq: number, roots: Array<RootView>, projects: Array<ProjectCard>, bookmarks: Array<BookmarkView>, };

export type Phase = "running" | "ready" | "stopping" | "ended";

/**
 * 工作区内的一个目录。界面之后只用 `rootId` 和 `rel` 指代它。
 */
export type Place = { rootId: RootId,
/**
 * 相对工作区的位置，`/` 分隔。工作区自身为空串。
 */
rel: string, path: string, };

/**
 * 一次性的启动凭据，只存在于内存。
 */
export type PlanId = string;

export type PortPlan = { number: number,
/**
 * 参数里写明了端口的位置，可以只为这一次换一个。
 */
adjustable: boolean, };

export type PortSignal = "closed" | "owned" | "foreign" | "unknown";

export type Presence = "present" | "missing" | "unknown";

export type Program = { "origin": "worktree", path: string, } | { "origin": "tool", name: string, };

export type ProgramFile = { path: string,
/**
 * 文件的修改时间。它不一定由当前版本的代码构建而来。
 */
modifiedMs: number | null, };

export type ProjectCard = { id: ProjectId, rootId: RootId, name: string,
/**
 * 磁盘上的目录名。
 */
folder: string,
/**
 * 相对工作区的位置，工作区自身为空串。
 */
rel: string, path: string, markers: Array<Marker>, gitAccess: GitAccess, pinned: boolean, hidden: boolean, lastOpenedMs: number | null,
/**
 * 在工作区里的工作树有几个。
 */
worktrees: number,
/**
 * 上次核对时主工作树的分支与提交。
 */
branch: string | null, head: Oid | null,
/**
 * 最近一轮扫描确认目录已不在原处。
 */
missing: boolean, };

/**
 * 用户对项目卡片的修改。为空的项保持不变。
 */
export type ProjectEdit = { name?: string, pinned?: boolean, hidden?: boolean, };

export type ProjectId = string;

export type ProjectView = { seq: number, project: ProjectCard, presence: Presence,
/**
 * 在工作区里的工作树，可以选中、比较和运行任务。
 */
worktrees: Array<WorktreeView>,
/**
 * 位于所有工作区之外的工作树，每个只列一次，只显示位置。
 */
outside: Array<string>,
/**
 * `outside` 里还留着记录的那些。绑定着它的任务和书签都在，重新添加它所在的目录之后可以接着用。
 */
retained: Array<RetainedWorktree>,
/**
 * 属于这个仓库、但仍登记在其他项目里的工作树。
 */
held: Array<HeldWorktree>, materials: Array<MaterialView>,
/**
 * 工作树和资料引用到的提交。本地缺失的不会出现。
 */
commits: Array<CommitInfo>,
/**
 * 普通目录第一层的内容。仓库项目不列。
 */
entries: Array<FolderEntry>, entriesTruncated: boolean,
/**
 * 暂时读不到仓库的原因。书签、资料等其余内容不受影响。
 */
issue: AppError | null, };

/**
 * 服务怎样才算就绪。
 */
export type Ready = { "type": "http", path: string, status: number,
/**
 * 响应是 JSON 对象，并且这些字段等于给定的值。
 */
jsonEquals?: Record<string, string | number | boolean | null>,
/**
 * 启动多久之后仍不符合，就标为未就绪。
 */
timeoutMs: number, };

/**
 * 资料目录现在同时是哪个项目，或者哪个项目的工作树。
 */
export type RegisteredAs = { projectId: ProjectId, project: string, worktree: boolean, };

export type RelocationPreview = { projectId: ProjectId, oldPath: string, place: Place, sameName: boolean,
/**
 * 之前记录过的提交有多少能在新位置找到。没有可核对的记录时为空。
 */
commits: KnownCommits | null,
/**
 * 会随项目一起改绑的同名资料目录数量。
 */
materials: number,
/**
 * 新位置已经登记成另一个项目时，它的名称。确认后两者合并。
 */
merges: string | null,
/**
 * 以上内容的指纹，确认时原样传回。
 */
seen: Fingerprint, };

/**
 * 移除工作区之前给用户看的内容。
 */
export type RemovalPreview = {
/**
 * 这份清单的指纹，确认时原样传回。
 */
seen: Fingerprint, projects: number, bookmarks: number, tasks: number,
/**
 * 用户确认、忽略或手工添加过的资料关联，包括其他工作区的项目引用这里资料的那些。
 */
reviews: number,
/**
 * 其他工作区的书签里，会保留下来、但不再带着资料和文件的。
 */
detachedBookmarks: number, };

/**
 * 在一个仓库里解析短号的结果。
 */
export type Resolution = { "kind": "commit", oid: Oid, } | { "kind": "missing" } | { "kind": "ambiguous", commits: Array<Oid>, objects: number, } | { "kind": "notCommit" } | { "kind": "severalHints" };

/**
 * 恢复前的核对结果。每一项都同时给出保存值和现值，由用户决定怎么继续。
 */
export type ResumePlan = { bookmark: BookmarkView, project: string, directory: DirectoryCheck, version: VersionCheck, material: MaterialCheck | null, task: TaskCheck | null, };

/**
 * 所在的工作区已经移除，但记录还在的工作树。
 */
export type RetainedWorktree = { id: WorktreeId, path: string, };

export type ReviewDecision = { "kind": "confirm", oid: Oid, } | { "kind": "ignore" } | { "kind": "reopen" };

/**
 * 比较的一端。
 */
export type Revision = { "kind": "commit", oid: Oid, } | { "kind": "worktree", worktreeId: WorktreeId, } | { "kind": "material", materialId: MaterialId, };

/**
 * 用户输入的短号在本地对应哪些提交。
 */
export type RevisionMatches = { resolution: Resolution, commits: Array<CommitInfo>, };

/**
 * 用户选定的扫描根。
 */
export type RootId = string;

export type RootView = { id: RootId, path: string,
/**
 * 最近一次完整扫描的时间。
 */
scannedMs: number | null, scanning: boolean, };

export type RunEnd = { endedMs: number, outcome: Outcome,
/**
 * 没有启动、或由系统信号结束时为空。
 */
exitCode: number | null,
/**
 * 失败不是由退出码说明时的原因。
 */
error: ErrorCode | null, };

/**
 * 从某个位置之后读到的状态和输出。
 */
export type RunFrame = { run: RunView, log: LogBatch,
/**
 * 下次带上它，只有出现更新的内容才会返回。
 */
version: number, };

export type RunId = string;

/**
 * 启动之前给用户核对的全部内容。
 */
export type RunPreview = {
/**
 * 启动凭据。暂时不能启动时为空，原因见 `blocker`。
 */
planId: PlanId | null, blocker: Blocker | null, taskId: TaskId, name: string, revision: number, kind: TaskKind,
/**
 * 任务绑定的目录。
 */
directory: string,
/**
 * 程序启动时所在的目录。
 */
cwd: string, program: ProgramFile | null, args: Array<string>, command: string,
/**
 * 程序会得到的环境变量，只列名称。
 */
environment: Array<string>, port: PortPlan | null, ready: Ready | null,
/**
 * 这次打开 DevDock 以来，已经用同样的内容启动过。
 */
familiar: boolean, };

export type RunSummary = { id: RunId, taskName: string, taskRevision: number,
/**
 * 当时的任务目录。
 */
directory: string, startedMs: number, end: RunEnd | null,
/**
 * 输出还在内存里，可以查看。
 */
hasOutput: boolean, };

/**
 * 一次运行的当前状态。进程、端口和就绪是三个独立的信号。
 */
export type RunView = { id: RunId, taskId: TaskId, projectId: ProjectId, worktreeId: WorktreeId | null, name: string, revision: number, kind: TaskKind, directory: string, command: string, startedMs: number, phase: Phase, port: number | null,
/**
 * 启动时的就绪检查。任务之后改过，也仍然按它检查。
 */
ready: Ready | null,
/**
 * 端口由谁监听。任务不使用端口时为空。
 */
listening: PortSignal | null,
/**
 * 就绪检查的结论。没有设置检查时为空。
 */
health: Health | null,
/**
 * 能证明由这次运行应答的地址。
 */
url: string | null,
/**
 * 已经请求停止。
 */
stopping: Stopping | null, end: RunEnd | null,
/**
 * 主进程退出后仍在运行、由 DevDock 一并结束的程序。
 */
leftovers: Array<string>, };

export type ScanEvent = { "kind": "started", rootId: RootId, generation: number, } | { "kind": "progress", generation: number, folders: number, projects: number, } | { "kind": "verified", generation: number, projectId: ProjectId, };

/**
 * 一轮扫描的结果，供「扫描结果」页展示。
 */
export type ScanReport = { rootId: RootId, generation: number, finishedMs: number, completeness: Completeness,
/**
 * 登记在这个工作区的位置上、目录也还在的全部项目，不论是从哪个工作区登记的。
 */
projects: Array<ScannedProject>,
/**
 * 这里的工作树，它的项目在别处或者找不到了。
 */
linked: Array<LinkedFolder>,
/**
 * 还没有登记的普通目录。
 */
folders: Array<ScannedFolder>, skipped: Array<Skipped>, missing: Array<MissingItem>, issues: Array<Issue>, };

export type ScannedFolder = { rel: string,
/**
 * 已作为资料出现在这些项目中。
 */
materialOf: Array<ProjectId>, };

export type ScannedProject = { projectId: ProjectId, name: string, rel: string, markers: Array<Marker>, gitAccess: GitAccess,
/**
 * 这个工作区里属于同一仓库的其他目录。许可之前根据 `.git` 文件推断，许可后由 Git 核实。
 */
linked: Array<string>, };

export type SearchHit = { kind: HitKind, projectId: ProjectId, project: string, worktreeId: WorktreeId | null, materialId: MaterialId | null, title: string,
/**
 * 命中的依据，例如短号、分支或所在目录。
 */
detail: string, exact: boolean, };

export type SearchResults = { hits: Array<SearchHit>,
/**
 * 索引还在建立，或有目录、结果超出上限。
 */
incomplete: boolean, };

export type SkipReason = "dependencies" | "buildOutput" | "hidden" | "link" | "submodule";

export type Skipped = { rel: string, reason: SkipReason, };

export type Stopping = "asked" | "unresponsive";

export type TaskBoard = { tasks: Array<TaskView>,
/**
 * 根据技术栈给出的模板，由用户决定是否添加。
 */
suggestions: Array<TaskSuggestion>,
/**
 * `package.json` 里的脚本名称。只列出来，不运行。
 */
scripts: Array<string>, };

/**
 * 恢复不会启动任务，这里只说明它和保存时是否相同。
 */
export type TaskCheck = { id: TaskId, name: string, savedRevision: number, currentRevision: number,
/**
 * 任务现在绑定到别的目录。
 */
moved: boolean, };

export type TaskDraft = {
/**
 * 修改已有任务时，传入编号和看到的版本号。
 */
seen: TaskSeen | null, projectId: ProjectId,
/**
 * 为空代表项目根目录。
 */
worktreeId: WorktreeId | null, name: string, spec: TaskSpec, };

export type TaskId = string;

export type TaskKind = "once" | "service";

export type TaskSeen = { id: TaskId, revision: number, };

export type TaskSpec = { v: number, kind: TaskKind, program: Program,
/**
 * 相对任务目录的位置，`/` 分隔。`.` 表示任务目录自身。
 */
cwd: string, args: Array<string>, port?: number | null, ready?: Ready | null, };

export type TaskSuggestion = { name: string,
/**
 * 依据的文件，例如 `go.mod`。
 */
evidence: string, command: string, spec: TaskSpec, };

export type TaskView = { id: TaskId, projectId: ProjectId, worktreeId: WorktreeId | null, name: string,
/**
 * 内容不能识别时为空，原因见 `broken`。修复之前不能运行。
 */
spec: TaskSpec | null, broken: BrokenSpec | null, revision: number,
/**
 * 使用默认端口时的命令，只用于显示。
 */
command: string,
/**
 * 任务绑定的目录。
 */
directory: string,
/**
 * 最近的一次运行，正在进行或刚刚结束。它没有启动起来，或者是在这次打开 DevDock 之前运行的，
 * 就没有输出可看，这里为空。
 */
run: RunView | null,
/**
 * 最近的在前。
 */
history: Array<RunSummary>, };

export type TextPreview = { text: string, size: number,
/**
 * 文件超过上限，只读取了开头。
 */
truncated: boolean, encoding: string, };

export type Tools = { git: GitTool,
/**
 * 用户选定的编辑器。
 */
editor: string | null,
/**
 * 在常见位置找到的编辑器。
 */
editors: Array<string>, };

export type Update = { seq: number, change: Change, };

export type VersionCheck = { "kind": "notRecorded" } | { "kind": "same", commit: CommitInfo, } | { "kind": "changed", from: CommitInfo, to: CommitInfo,
/**
 * 当前版本独有的提交数。
 */
ahead: number,
/**
 * 保存时的版本独有的提交数。大于零说明历史被改写或换过分支。
 */
behind: number, files: number, } | { "kind": "lost", oid: Oid, current: CommitInfo | null, } | { "kind": "unknown", oid: Oid, reason: AppError, };

export type WorktreeId = string;

export type WorktreeView = { id: WorktreeId, name: string, path: string,
/**
 * 与项目目录相同的主工作树。
 */
main: boolean, branch: string | null, head: Oid | null,
/**
 * 分支与提交的核对时间。
 */
checkedMs: number, presence: Presence, };
