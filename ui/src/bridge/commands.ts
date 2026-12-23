//! 页面调用 Rust 的唯一入口。命令名与参数对应 src-tauri/src/commands。

import { Channel, invoke } from '@tauri-apps/api/core'
import { toFailure } from './errors'
import type {
  AccessOutcome,
  BookmarkDraft,
  BookmarkId,
  BookmarkView,
  CommitInfo,
  Comparison,
  Fingerprint,
  LinkSeen,
  LocalChanges,
  MaterialDetail,
  MaterialId,
  Oid,
  OpenTarget,
  Overview,
  Place,
  PlanId,
  ProjectEdit,
  ProjectId,
  ProjectView,
  RelocationPreview,
  RemovalPreview,
  ResumePlan,
  ReviewDecision,
  Revision,
  RevisionMatches,
  RootId,
  RunFrame,
  RunId,
  RunPreview,
  RunView,
  ScanEvent,
  ScanReport,
  SearchResults,
  TaskBoard,
  TaskDraft,
  TaskId,
  TextPreview,
  Tools,
  Update,
  WorktreeId,
} from './types'

/** 真实工作区或样例。两者的数据文件、目录和后台任务完全分开。 */
export type Space = 'local' | 'sample'

export type OpenAction = 'reveal' | 'edit'

async function call<R>(command: string, args: Record<string, unknown> = {}): Promise<R> {
  try {
    return await invoke<R>(command, args)
  } catch (cause) {
    throw toFailure(cause)
  }
}

function channel<T>(receive: (message: T) => void): Channel<T> {
  const channel = new Channel<T>()
  channel.onmessage = receive
  return channel
}

/** 针对某个数据空间的命令。 */
export function commandsFor(space: Space) {
  const on = <R>(command: string, args: Record<string, unknown> = {}) =>
    call<R>(command, { space, ...args })

  return {
    subscribe: (receive: (update: Update) => void) =>
      on<void>('subscribe', { onUpdate: channel(receive) }),
    overview: () => on<Overview>('overview'),
    search: (text: string) => on<SearchResults>('search', { text }),

    pickRoot: () => on<RootId | null>('pick_root'),
    pickPlace: (title: string) => on<Place | null>('pick_place', { title }),
    scanRoot: (rootId: RootId, receive: (event: ScanEvent) => void) =>
      on<ScanReport>('scan_root', { rootId, onEvent: channel(receive) }),
    cancelScan: (rootId: RootId) => on<void>('cancel_scan', { rootId }),
    scanReport: (rootId: RootId) => on<ScanReport | null>('scan_report', { rootId }),
    rootUsage: (rootId: RootId) => on<RemovalPreview>('root_usage', { rootId }),
    /** `seen` 来自用户确认的那份预览。清单在那之后变过时拒绝。 */
    removeRoot: (rootId: RootId, seen: Fingerprint) => on<void>('remove_root', { rootId, seen }),

    registerFolder: (rootId: RootId, rel: string) =>
      on<ProjectId>('register_folder', { rootId, rel }),
    editProject: (projectId: ProjectId, edit: ProjectEdit) =>
      on<void>('edit_project', { projectId, edit }),
    openProject: (projectId: ProjectId) => on<void>('open_project', { projectId }),
    setGitAccess: (projectId: ProjectId, allowed: boolean) =>
      on<AccessOutcome>('set_git_access', { projectId, allowed }),
    getProject: (projectId: ProjectId) => on<ProjectView>('get_project', { projectId }),
    refreshProject: (projectId: ProjectId) => on<ProjectId>('refresh_project', { projectId }),
    watchProject: (projectId: ProjectId, worktreeId: WorktreeId | null) =>
      on<void>('watch_project', { projectId, worktreeId }),
    unwatchProject: () => on<void>('unwatch_project'),
    previewRelocation: (projectId: ProjectId, place: Place) =>
      on<RelocationPreview>('preview_relocation', {
        projectId,
        rootId: place.rootId,
        rel: place.rel,
      }),
    relocateProject: ({ projectId, place, seen }: RelocationPreview) =>
      on<void>('relocate_project', { projectId, rootId: place.rootId, rel: place.rel, seen }),

    getMaterial: (projectId: ProjectId, materialId: MaterialId) =>
      on<MaterialDetail>('get_material', { projectId, materialId }),
    reviewMaterial: (
      projectId: ProjectId,
      materialId: MaterialId,
      seen: LinkSeen,
      decision: ReviewDecision,
    ) => on<void>('review_material', { projectId, materialId, seen, decision }),
    attachMaterial: (projectId: ProjectId, place: Place, oid: Oid | null) =>
      on<MaterialId>('attach_material', { projectId, rootId: place.rootId, rel: place.rel, oid }),
    relocateMaterial: (projectId: ProjectId, materialId: MaterialId, place: Place) =>
      on<void>('relocate_material', {
        projectId,
        materialId,
        rootId: place.rootId,
        rel: place.rel,
      }),
    previewFile: (target: OpenTarget) => on<TextPreview>('preview_file', { target }),

    worktreeStatus: (projectId: ProjectId, worktreeId: WorktreeId) =>
      on<LocalChanges>('worktree_status', { projectId, worktreeId }),
    localChanges: (projectId: ProjectId, worktreeId: WorktreeId) =>
      on<LocalChanges>('local_changes', { projectId, worktreeId }),
    history: (projectId: ProjectId, worktreeId: WorktreeId | null, limit: number) =>
      on<CommitInfo[]>('history', { projectId, worktreeId, limit }),
    resolveRevision: (projectId: ProjectId, text: string) =>
      on<RevisionMatches>('resolve_revision', { projectId, text }),
    compareRevisions: (projectId: ProjectId, from: Revision, to: Revision, offset: number) =>
      on<Comparison>('compare_revisions', { projectId, from, to, offset }),

    /** 更新已有的书签时，`seen` 是眼前这一版的指纹。它在那之后变过时拒绝。 */
    saveBookmark: (draft: BookmarkDraft, seen?: Fingerprint) =>
      on<BookmarkView>('save_bookmark', { draft, seen }),
    deleteBookmark: (bookmarkId: BookmarkId) => on<void>('delete_bookmark', { bookmarkId }),
    previewResume: (bookmarkId: BookmarkId) => on<ResumePlan>('preview_resume', { bookmarkId }),

    taskBoard: (projectId: ProjectId) => on<TaskBoard>('task_board', { projectId }),
    saveTask: (draft: TaskDraft) => on<TaskId>('save_task', { draft }),
    deleteTask: (taskId: TaskId) => on<void>('delete_task', { taskId }),
    prepareRun: (taskId: TaskId, port: number | null) =>
      on<RunPreview>('prepare_run', { taskId, port }),
    startRun: (planId: PlanId) => on<RunView>('start_run', { planId }),
    stopRun: (runId: RunId, force: boolean) => on<void>('stop_run', { runId, force }),
    watchRun: (runId: RunId, after: number, seen: number) =>
      on<RunFrame>('watch_run', { runId, after, seen }),
    activeRuns: () => on<RunView[]>('active_runs'),
    openRun: (runId: RunId) => on<void>('open_run', { runId }),
    pickTool: (name: string) => on<boolean>('pick_tool', { name }),
    useFoundTool: (name: string) => on<void>('use_found_tool', { name }),

    openTarget: (target: OpenTarget, action: OpenAction) =>
      on<void>('open_target', { target, action }),
  }
}

export type Commands = ReturnType<typeof commandsFor>

/** 与数据空间无关的命令。工具设置只有一份，样例也使用它。 */
export const machine = {
  tools: () => call<Tools>('tools'),
  pickGit: () => call<Tools>('pick_git'),
  resetGit: () => call<Tools>('reset_git'),
  pickEditor: () => call<Tools>('pick_editor'),
  useEditor: (program: string | null) => call<Tools>('use_editor', { program }),
  openSample: () => call<void>('open_sample'),
  resetSample: () => call<void>('reset_sample'),
  openDataFolder: () => call<void>('open_data_folder'),

  /** 要退出但还有任务在运行时，收到这些任务。 */
  watchExit: (receive: (runs: RunView[]) => void) =>
    call<void>('watch_exit', { onRequest: channel(receive) }),
  exitShown: () => call<void>('exit_shown'),
  quit: () => call<void>('quit'),
  runInBackground: () => call<void>('run_in_background'),
}
