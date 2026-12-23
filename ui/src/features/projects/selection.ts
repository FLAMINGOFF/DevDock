//! 项目页实际显示的是哪一项。
//!
//! 没有明确选择时，页面采用默认值。页面和「保存位置」都从这里取，保存下来的就是用户看到的。

import type { MaterialFilter, ProjectPlace, Tab } from '../../app/navigation'
import type {
  MaterialView,
  Oid,
  ProjectView,
  RetainedWorktree,
  TaskView,
  WorktreeId,
  WorktreeView,
} from '../../bridge/types'

/** 任务和书签绑定的目录，也可以是工作区之外、只剩记录的那些。 */
export type Tree = WorktreeView | RetainedWorktree

const REPOSITORY: [Tab, ...Tab[]] = ['materials', 'compare', 'changes', 'tasks']
const FOLDER: [Tab, ...Tab[]] = ['files', 'tasks']
/** 还没有许可读取的仓库，能用的只有任务。 */
const LOCKED: [Tab, ...Tab[]] = ['tasks']

export function readable({ project }: ProjectView): boolean {
  return project.markers.includes('git') && project.gitAccess === 'allowed'
}

export function tabsOf(view: ProjectView): [Tab, ...Tab[]] {
  if (readable(view)) return REPOSITORY
  return view.project.markers.includes('git') ? LOCKED : FOLDER
}

/** 选中的标签不适用于这个项目时，回到第一个。 */
export function currentTab(view: ProjectView, { tab }: ProjectPlace): Tab {
  const tabs = tabsOf(view)
  return tabs.includes(tab) ? tab : tabs[0]
}

/** 不读取仓库时没有工作树之分，只有项目目录。 */
export function currentTree(view: ProjectView, place: ProjectPlace): WorktreeView | null {
  if (!readable(view)) return null
  const { worktrees } = view
  const chosen = worktrees.find(tree => tree.id === place.worktreeId)
  return chosen ?? worktrees.find(tree => tree.main) ?? worktrees[0] ?? null
}

/** 选中的工作树在工作区之外，例如书签绑定在已经移除的工作区里。这时页面上显示的是另一个。 */
export function awayTree(view: ProjectView, place: ProjectPlace): RetainedWorktree | null {
  return view.retained.find(tree => tree.id === place.worktreeId) ?? null
}

export function passes(filter: MaterialFilter, material: MaterialView, head: Oid | null): boolean {
  switch (filter) {
    case 'all':
      return material.state !== 'ignored'
    case 'current':
      return material.state !== 'ignored' && material.oid !== null && material.oid === head
    case 'pending':
      return material.state === 'candidate'
    case 'ignored':
      return material.state === 'ignored'
  }
}

/** 用户点选的资料始终显示，即使处理之后已经不在当前筛选里。没有点选过时是列表里的第一份。 */
export function currentMaterial(
  view: ProjectView,
  tree: WorktreeView | null,
  place: ProjectPlace,
): MaterialView | null {
  const chosen = view.materials.find(material => material.id === place.materialId)
  const first = () =>
    view.materials.find(material => passes(place.filter, material, tree?.head ?? null))
  return chosen ?? first() ?? null
}

/** 正在预览的文件属于点选过的那份资料，默认显示的资料没有。 */
export function currentFile(material: MaterialView, place: ProjectPlace): string | null {
  return material.id === place.materialId ? place.file : null
}

/** 任务绑定的目录是不是正在查看的这一个。没有指定工作树和指定主工作树，说的都是项目目录。 */
export function isHere(view: ProjectView, tree: Tree | null, task: TaskView): boolean {
  return directoryId(view, task.worktreeId) === directoryId(view, tree?.id ?? null)
}

export function directoryId(view: ProjectView, worktreeId: WorktreeId | null): WorktreeId | null {
  const main = view.worktrees.find(tree => tree.main)
  return worktreeId === main?.id ? null : worktreeId
}

/** 没有点选过时，先显示正在查看的目录里的任务。 */
export function currentTask(
  tasks: TaskView[],
  view: ProjectView,
  tree: WorktreeView | null,
  place: ProjectPlace,
): TaskView | null {
  const chosen = tasks.find(task => task.id === place.taskId)
  return chosen ?? tasks.find(task => isHere(view, tree, task)) ?? tasks[0] ?? null
}
