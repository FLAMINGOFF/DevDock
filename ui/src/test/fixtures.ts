//! 合成的数据。编号由测试生成，与任何真实仓库无关。

import type {
  BookmarkView,
  CommitInfo,
  LocalChanges,
  LocalFile,
  MaterialDetail,
  MaterialView,
  Oid,
  Overview,
  ProjectCard,
  ProjectView,
  RootView,
  RunPreview,
  RunView,
  TaskView,
  WorktreeView,
} from '../bridge/types'

export const NOW = Date.now()

export function oid(digit: string): Oid {
  return digit.repeat(40)
}

export function commit(digit: string, subject: string): CommitInfo {
  return { oid: oid(digit), short: digit.repeat(7), committedMs: NOW, subject }
}

export const root: RootView = {
  id: 'root',
  path: 'D:\\work',
  scannedMs: NOW,
  scanning: false,
}

export function card(change: Partial<ProjectCard> = {}): ProjectCard {
  const name = change.name ?? 'Harbor'
  return {
    id: 'harbor',
    rootId: root.id,
    name,
    folder: name,
    rel: name,
    path: `D:\\work\\${name}`,
    markers: ['git', 'go'],
    gitAccess: 'allowed',
    pinned: false,
    hidden: false,
    lastOpenedMs: null,
    worktrees: 1,
    branch: 'main',
    head: oid('b'),
    missing: false,
    ...change,
  }
}

export function tree(change: Partial<WorktreeView> = {}): WorktreeView {
  return {
    id: 'main-tree',
    name: 'Harbor',
    path: 'D:\\work\\Harbor',
    main: true,
    branch: 'main',
    head: oid('b'),
    checkedMs: NOW,
    presence: 'present',
    ...change,
  }
}

export function material(change: Partial<MaterialView> = {}): MaterialView {
  const folder = change.folder ?? 'Harbor-review-bbbbbbb'
  return {
    id: 'review',
    folder,
    path: `D:\\work\\${folder}`,
    title: null,
    label: 'review',
    round: null,
    hint: 'bbbbbbb',
    oid: oid('b'),
    state: 'candidate',
    presence: 'present',
    files: 1,
    modifiedMs: NOW,
    manual: false,
    registered: null,
    ...change,
  }
}

export function detail(
  material: MaterialView,
  change: Partial<MaterialDetail> = {},
): MaterialDetail {
  return {
    material,
    hints: [material.hint],
    resolution: material.oid ? { kind: 'commit', oid: material.oid } : { kind: 'missing' },
    commits: [],
    entries: [],
    entriesTruncated: false,
    issue: null,
    ...change,
  }
}

export function project(change: Partial<ProjectView> = {}): ProjectView {
  return {
    seq: 0,
    project: card(),
    presence: 'present',
    worktrees: [tree()],
    outside: [],
    retained: [],
    held: [],
    materials: [],
    commits: [commit('b', '修复重连')],
    entries: [],
    entriesTruncated: false,
    issue: null,
    ...change,
  }
}

export function bookmark(change: Partial<BookmarkView> = {}): BookmarkView {
  return {
    id: 'bookmark',
    projectId: 'harbor',
    worktreeId: 'main-tree',
    directory: 'D:\\work\\Harbor',
    materialId: null,
    material: null,
    file: null,
    taskId: null,
    task: null,
    head: oid('b'),
    note: '核对重启',
    savedMs: NOW,
    seen: 'seen',
    ...change,
  }
}

export function task(change: Partial<TaskView> = {}): TaskView {
  return {
    id: 'demo',
    projectId: 'harbor',
    worktreeId: 'main-tree',
    name: '启动演示',
    spec: {
      v: 1,
      kind: 'service',
      program: { origin: 'worktree', path: 'bin/harbor.exe' },
      cwd: '.',
      args: ['demo', '-listen', '127.0.0.1:{port}'],
      port: 8080,
      ready: { type: 'http', path: '/health', status: 200, timeoutMs: 15_000 },
    },
    broken: null,
    revision: 1,
    command: '.\\bin\\harbor.exe demo -listen 127.0.0.1:8080',
    directory: 'D:\\work\\Harbor',
    run: null,
    history: [],
    ...change,
  }
}

export function run(change: Partial<RunView> = {}): RunView {
  return {
    id: 'run',
    taskId: 'demo',
    projectId: 'harbor',
    worktreeId: 'main-tree',
    name: '启动演示',
    revision: 1,
    kind: 'service',
    directory: 'D:\\work\\Harbor',
    command: '.\\bin\\harbor.exe demo -listen 127.0.0.1:8080',
    startedMs: NOW,
    phase: 'running',
    port: 8080,
    ready: { type: 'http', path: '/health', status: 200, timeoutMs: 15_000 },
    listening: 'closed',
    health: { state: 'waiting' },
    url: null,
    stopping: null,
    end: null,
    leftovers: [],
    ...change,
  }
}

export function preview(change: Partial<RunPreview> = {}): RunPreview {
  return {
    planId: 'plan',
    blocker: null,
    taskId: 'demo',
    name: '启动演示',
    revision: 1,
    kind: 'service',
    directory: 'D:\\work\\Harbor',
    cwd: 'D:\\work\\Harbor',
    program: { path: 'D:\\work\\Harbor\\bin\\harbor.exe', modifiedMs: NOW },
    args: ['demo', '-listen', '127.0.0.1:8080'],
    command: '.\\bin\\harbor.exe demo -listen 127.0.0.1:8080',
    environment: ['PATH', 'TEMP'],
    port: { number: 8080, adjustable: true },
    ready: { type: 'http', path: '/health', status: 200, timeoutMs: 15_000 },
    familiar: false,
    ...change,
  }
}

export function overview(change: Partial<Overview> = {}): Overview {
  return { seq: 0, roots: [root], projects: [card()], bookmarks: [], ...change }
}

export function changes(worktreeId: string, files: Partial<LocalFile>[] = []): LocalChanges {
  const all = files.map(file => ({
    path: 'main.go',
    oldPath: null,
    staged: null,
    unstaged: null,
    untracked: false,
    conflicted: false,
    folder: false,
    ...file,
  }))
  const known = all.filter(file => !file.folder)
  return {
    worktreeId,
    head: oid('b'),
    branch: 'main',
    checkedMs: NOW,
    summary: {
      files: known.length,
      staged: known.filter(file => file.staged).length,
      unstaged: known.filter(file => file.unstaged).length,
      untracked: known.filter(file => file.untracked).length,
      conflicted: known.filter(file => file.conflicted).length,
      untrackedFolders: all.length - known.length,
    },
    files: all,
    truncated: false,
  }
}
