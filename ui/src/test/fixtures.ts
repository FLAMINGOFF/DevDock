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
    ...file,
  }))
  return {
    worktreeId,
    head: oid('b'),
    branch: 'main',
    checkedMs: NOW,
    summary: {
      files: all.length,
      staged: all.filter(file => file.staged).length,
      unstaged: all.filter(file => file.unstaged).length,
      untracked: all.filter(file => file.untracked).length,
      conflicted: all.filter(file => file.conflicted).length,
    },
    files: all,
    truncated: false,
  }
}
