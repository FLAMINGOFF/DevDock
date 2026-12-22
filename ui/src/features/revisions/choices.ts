//! 比较两端可以选择的版本。

import type { CommitInfo, ProjectView, Revision } from '../../bridge/types'
import { baseName } from '../../components/format'

export interface Choice {
  key: string
  revision: Revision
  label: string
}

export interface ChoiceGroup {
  label: string
  choices: Choice[]
}

export function revisionKey(revision: Revision): string {
  switch (revision.kind) {
    case 'commit':
      return revision.oid
    case 'worktree':
      return `worktree ${revision.worktreeId}`
    case 'material':
      return `material ${revision.materialId}`
  }
}

/** 工作树在前，其次是资料，最后是提交。`extra` 是用户另外查找到的提交。 */
export function choicesOf(
  view: ProjectView,
  history: CommitInfo[],
  extra: CommitInfo[],
): ChoiceGroup[] {
  const known = new Map(view.commits.map(commit => [commit.oid, commit]))
  const choice = (revision: Revision, label: string): Choice => ({
    key: revisionKey(revision),
    revision,
    label,
  })
  const trees = view.worktrees.flatMap(tree => {
    if (!tree.head || tree.presence !== 'present') return []
    const place = view.worktrees.length > 1 ? `${baseName(tree.path)} · ` : ''
    const short = known.get(tree.head)?.short ?? ''
    const label = `${place}${tree.branch ?? '分离 HEAD'} · ${short}`
    return [choice({ kind: 'worktree', worktreeId: tree.id }, label)]
  })
  const materials = view.materials.flatMap(material => {
    const commit = material.oid && known.get(material.oid)
    if (!commit || material.state === 'ignored') return []
    const label = `${material.title ?? material.folder} · ${commit.short}`
    return [choice({ kind: 'material', materialId: material.id }, label)]
  })
  const listed = new Set(history.map(commit => commit.oid))
  const commits = [...extra.filter(commit => !listed.has(commit.oid)), ...history].map(commit =>
    choice({ kind: 'commit', oid: commit.oid }, `${commit.short} ${commit.subject}`),
  )
  return [
    { label: '工作树当前的提交', choices: trees },
    { label: '关联资料', choices: materials },
    { label: '最近的提交', choices: commits },
  ].filter(group => group.choices.length > 0)
}
