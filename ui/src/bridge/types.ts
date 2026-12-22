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

export type BookmarkDraft = { 
/**
 * 更新已有书签时传入它的编号。
 */
id: BookmarkId | null, projectId: ProjectId, worktreeId: WorktreeId | null, materialId: MaterialId | null, 
/**
 * 资料目录内的文件，`/` 分隔。
 */
file: string | null, note: string, };

export type BookmarkId = string;

export type BookmarkView = { id: BookmarkId, projectId: ProjectId, worktreeId: WorktreeId | null, 
/**
 * 保存时的工作目录。
 */
directory: string, materialId: MaterialId | null, 
/**
 * 保存时的资料目录名。
 */
material: string | null, file: string | null, head: Oid | null, note: string, savedMs: number, };

export type Change = { "kind": "catalog" } | { "kind": "project", projectId: ProjectId, } | { "kind": "worktree", projectId: ProjectId, worktreeId: WorktreeId, } | { "kind": "scan", rootId: RootId, running: boolean, };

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

export type DirectoryCheck = { saved: string, current: string, presence: Presence, };

export type EntryKind = "file" | "folder" | "link";

export type ErrorCode = "ACCESS_DENIED" | "OUT_OF_SCOPE" | "PATH_MISSING" | "GIT_NOT_ALLOWED" | "GIT_MISSING" | "GIT_UNSUPPORTED" | "GIT_UNTRUSTED" | "GIT_TIMEOUT" | "GIT_FAILED" | "GIT_TOO_LARGE" | "NOT_A_REPOSITORY" | "NO_COMMITS" | "REPO_CHANGED" | "AMBIGUOUS_REV" | "UNKNOWN_REV" | "STALE" | "NOT_FOUND" | "INVALID_INPUT" | "CANCELLED" | "EDITOR_NOT_SET" | "WATCH_FAILED" | "PROGRAM_MISSING" | "LAUNCH_FAILED" | "PORT_BUSY" | "PLAN_CHANGED" | "RUN_ACTIVE" | "RUN_FINISHED" | "SERVICE_EXITED" | "STORE_FAILED" | "INTERNAL";

export type FileChange = { path: string, oldPath: string | null, 
/**
 * 二进制文件没有行数。
 */
lines: LineCount | null, };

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
 * 文件太多，只列出了前一部分。
 */
truncated: boolean, };

export type LocalFile = { path: string, oldPath: string | null, staged: LocalChange | null, unstaged: LocalChange | null, untracked: boolean, conflicted: boolean, };

/**
 * 同一个文件可以同时出现在暂存与未暂存里，`files` 按路径去重。
 */
export type LocalSummary = { files: number, staged: number, unstaged: number, untracked: number, conflicted: number, };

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
modifiedMs: number | null, };

export type MissingItem = { kind: MissingKind, projectId: ProjectId, displayPath: string, };

export type MissingKind = "project" | "worktree" | "material";

/**
 * 完整对象编号，40 位（SHA-1）或 64 位（SHA-256）小写十六进制。
 */
export type Oid = string;

export type OpenTarget = { "kind": "project", projectId: ProjectId, file: string | null, } | { "kind": "worktree", projectId: ProjectId, worktreeId: WorktreeId, file: string | null, } | { "kind": "material", projectId: ProjectId, materialId: MaterialId, file: string | null, };

export type Overview = { 
/**
 * 生成快照时的变化序号。
 */
seq: number, roots: Array<RootView>, projects: Array<ProjectCard>, bookmarks: Array<BookmarkView>, };

/**
 * 工作区内的一个目录。界面之后只用 `rootId` 和 `rel` 指代它。
 */
export type Place = { rootId: RootId, 
/**
 * 相对工作区的位置，`/` 分隔。工作区自身为空串。
 */
rel: string, path: string, };

export type Presence = "present" | "missing" | "unknown";

export type ProjectCard = { id: ProjectId, rootId: RootId, name: string, 
/**
 * 磁盘上的目录名。
 */
folder: string, 
/**
 * 相对工作区的位置，工作区自身为空串。
 */
rel: string, path: string, markers: Array<Marker>, gitAccess: GitAccess, pinned: boolean, hidden: boolean, lastOpenedMs: number | null, worktrees: number, 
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

export type ProjectView = { seq: number, project: ProjectCard, presence: Presence, worktrees: Array<WorktreeView>, 
/**
 * Git 登记了、但位于所有工作区之外的工作树。只显示位置。
 */
outside: Array<string>, materials: Array<MaterialView>, 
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
merges: string | null, };

/**
 * 在一个仓库里解析短号的结果。
 */
export type Resolution = { "kind": "commit", oid: Oid, } | { "kind": "missing" } | { "kind": "ambiguous", commits: Array<Oid>, objects: number, } | { "kind": "notCommit" } | { "kind": "severalHints" };

/**
 * 恢复前的核对结果。每一项都同时给出保存值和现值，由用户决定怎么继续。
 */
export type ResumePlan = { bookmark: BookmarkView, project: string, directory: DirectoryCheck, version: VersionCheck, material: MaterialCheck | null, };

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

/**
 * 移除工作区会一并删除的记录数量，确认前展示。
 */
export type RootUsage = { projects: number, bookmarks: number, 
/**
 * 用户确认或忽略过的资料关联。
 */
reviews: number, };

export type RootView = { id: RootId, path: string, 
/**
 * 最近一次完成扫描的时间。
 */
scannedMs: number | null, scanning: boolean, };

export type ScanEvent = { "kind": "started", rootId: RootId, generation: number, } | { "kind": "progress", generation: number, folders: number, projects: number, } | { "kind": "verified", generation: number, projectId: ProjectId, };

/**
 * 一轮扫描的结果，供「扫描结果」页展示。
 */
export type ScanReport = { rootId: RootId, generation: number, finishedMs: number, completeness: Completeness, projects: Array<ScannedProject>, folders: Array<ScannedFolder>, skipped: Array<Skipped>, missing: Array<MissingItem>, issues: Array<Issue>, };

export type ScannedFolder = { rel: string, 
/**
 * 已作为资料出现在这些项目中。
 */
materialOf: Array<ProjectId>, };

export type ScannedProject = { projectId: ProjectId, name: string, rel: string, markers: Array<Marker>, gitAccess: GitAccess, 
/**
 * 根据 `.git` 文件推断属于本仓库的目录。许可后由 Git 核实。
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
