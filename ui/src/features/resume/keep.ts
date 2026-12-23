//! 「保存位置」可以记下哪个目录，带上哪些资料和任务，默认是哪一个。
//!
//! 更新书签会整条换掉它。页面上没有显示的内容不等于用户不要，所以书签原有的目录、资料、文件和任务总在
//! 候选里，只有用户自己改选或取消，才会换掉或去掉。

import type { ProjectPlace } from '../../app/navigation'
import type {
  BookmarkView,
  MaterialId,
  Oid,
  ProjectView,
  TaskId,
  TaskView,
  WorktreeView,
} from '../../bridge/types'
import {
  currentFile,
  currentTab,
  currentTask,
  directoryId,
  isHere,
  readable,
  type Tree,
} from '../projects/selection'

interface Choice {
  key: string
  name: string
}

/** 一个工作目录。`tree` 为空表示项目目录。 */
export interface Folder extends Choice {
  tree: Tree | null
}

/** 一份资料，以及其中的文件。 */
export interface Spot extends Choice {
  materialId: MaterialId
  file: string | null
}

export interface Runnable extends Choice {
  taskId: TaskId
}

export interface Choices<T> {
  options: T[]
  /** 用户没有动过时带上的那一个。 */
  usual: T | undefined
}

/**
 * 保存之后记下的目录。更新书签时，它原来的目录和页面上显示的可能不是同一个。
 *
 * 打开项目时先显示的是主工作树，书签的目录也可能显示不出来，例如在工作区之外，或者收回了读取仓库的许可。
 * 所以用户点选过页面上的这一个，才默认改过去。
 */
export function folderChoices(
  view: ProjectView,
  tree: WorktreeView | null,
  place: ProjectPlace,
  target: BookmarkView | undefined,
): { options: Folder[]; usual: Folder } {
  const folder = (tree: Tree | null): Folder => ({
    key: tree?.id ?? '',
    name: tree?.path ?? view.project.path,
    tree,
  })
  const here = folder(tree)
  if (!target || stays(view, tree, target)) return { options: [here], usual: here }
  const known: Tree[] = [...view.worktrees, ...view.retained]
  const { worktreeId: id, directory: path } = target
  const original = known.find(tree => tree.id === id) ?? (id === null ? null : { id, path })
  const kept = folder(original)
  const chosen = tree !== null && tree.id === place.worktreeId
  return { options: [here, kept], usual: chosen ? here : kept }
}

/** 这个目录和书签原来的是不是同一个。 */
export function stays(view: ProjectView, tree: Tree | null, target: BookmarkView): boolean {
  return directoryId(view, target.worktreeId) === directoryId(view, tree?.id ?? null)
}

/** 目录现在的版本。读不到时没有值，这时书签仍然记着原来的。 */
export function currentHead(view: ProjectView, tree: Tree | null): Oid | null | undefined {
  const shown = view.worktrees.find(item => item.id === tree?.id)
  return readable(view) && shown?.presence === 'present' ? shown.head : undefined
}

/** `openedId` 是打开窗口时页面上的那一份，或者之前点选过的。 */
export function materialChoices(
  view: ProjectView,
  place: ProjectPlace,
  target: BookmarkView | undefined,
  openedId: MaterialId | null | undefined,
): Choices<Spot> {
  const spot = (materialId: MaterialId, file: string | null, known: string | null): Spot => {
    const material = view.materials.find(material => material.id === materialId)
    const title = material?.title ?? material?.folder ?? known
    const name = `资料「${title}」${file ? `中的 ${file}` : ''}`
    return { key: `${materialId}/${file ?? ''}`, name, materialId, file }
  }
  const opened = view.materials.find(material => material.id === openedId)
  const here = opened && spot(opened.id, currentFile(opened, place), null)
  const kept = target?.materialId
    ? spot(target.materialId, target.file, target.material)
    : undefined
  // 同一份资料，只有一边打开着文件，说的就是同一处。
  if (here && here.materialId === kept?.materialId && !(here.file && kept.file)) {
    const same = here.file ? here : kept
    return { options: [same], usual: same }
  }
  const chosen = here !== undefined && here.materialId === place.materialId
  return choices(here, kept, currentTab(view, place) === 'materials', chosen)
}

/**
 * `folder` 是要记下的目录。`tasks` 为空表示还没有读出来，这时只有书签原有的那一个可以选。
 */
export function taskChoices(
  view: ProjectView,
  tree: WorktreeView | null,
  folder: Tree | null,
  place: ProjectPlace,
  target: BookmarkView | undefined,
  tasks: TaskView[] = [],
): Choices<Runnable> & { elsewhere: TaskView[] } {
  const looking = currentTab(view, place) === 'tasks'
  const shown = looking
    ? currentTask(tasks, view, tree, place)
    : tasks.find(task => task.id === place.taskId)
  const original = tasks.find(task => task.id === target?.taskId)
  // 书签只记一个目录，绑定在别处的任务不能一起保存。书签的目录没有换时，它原有的任务仍然可以留着。
  const fits = (task: TaskView) =>
    isHere(view, folder, task) ||
    (task === original && target !== undefined && stays(view, folder, target))
  const option = (taskId: TaskId, name: string | null): Runnable => ({
    key: taskId,
    name: `任务「${name}」`,
    taskId,
  })
  const here = shown && fits(shown) ? option(shown.id, shown.name) : undefined
  const kept =
    target?.taskId && (!original || fits(original))
      ? option(target.taskId, original?.name ?? target.task)
      : undefined
  const wanted = new Set([looking ? shown : undefined, original])
  return {
    ...choices(here, kept, looking, here !== undefined && here.taskId === place.taskId),
    elsewhere: [...wanted].filter(task => task != null).filter(task => !fits(task)),
  }
}

/**
 * 正在看的标签页里，用户点选的优先，其次是书签原有的，最后才是页面自己选中的第一项。其他标签页里默认只带
 * 书签原有的。
 */
function choices<T extends Choice>(
  here: T | undefined,
  kept: T | undefined,
  looking: boolean,
  chosen: boolean,
): Choices<T> {
  const options = [here, here?.key === kept?.key ? undefined : kept]
  return {
    options: options.filter(option => option !== undefined),
    usual: looking && here && (chosen || !kept) ? here : kept,
  }
}
