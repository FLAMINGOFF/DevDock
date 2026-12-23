//! 当前页面与项目页里的选择。只存在于本次运行，不写入数据文件。

import { createContext, useContext, useEffect, useMemo, useRef, useState } from 'react'
import { useSpace } from '../bridge/space'
import type {
  BookmarkId,
  MaterialId,
  ProjectId,
  Revision,
  RootId,
  RunView,
  TaskId,
  WorktreeId,
} from '../bridge/types'

export type Tab = 'files' | 'materials' | 'compare' | 'changes' | 'tasks'

export type MaterialFilter = 'all' | 'current' | 'pending' | 'ignored'

/** 项目页里的选择。为空的项由页面采用默认值。 */
export interface ProjectPlace {
  page: 'project'
  projectId: ProjectId
  tab: Tab
  worktreeId: WorktreeId | null
  filter: MaterialFilter
  materialId: MaterialId | null
  /** 正在预览的文件。选中资料时位于资料目录，否则位于项目目录。 */
  file: string | null
  from: Revision | null
  to: Revision | null
  taskId: TaskId | null
  /** 从哪个书签恢复而来。再次保存时默认更新它。 */
  bookmarkId: BookmarkId | null
}

export type View =
  | { page: 'home' }
  | { page: 'scan'; rootId: RootId }
  | { page: 'resume'; bookmarkId: BookmarkId }
  | { page: 'settings' }
  | ProjectPlace

export interface Navigation {
  view: View
  go: (view: View) => void
  /** 用户主动打开项目，会记为最近使用。省略的选择沿用上次离开时的。 */
  openProject: (projectId: ProjectId, choice?: Partial<ProjectPlace>) => void
  /** 项目并入另一个之后，如果还停在它那一页就转过去。 */
  follow: (from: ProjectId, to: ProjectId) => void
  /** 改变当前项目页里的选择。 */
  choose: (choice: Partial<ProjectPlace>) => void
}

export const NavigationContext = createContext<Navigation | null>(null)

export function useNavigation(): Navigation {
  const value = useContext(NavigationContext)
  if (!value) throw new Error('缺少 NavigationContext')
  return value
}

export function useNavigationState(): Navigation {
  const { api } = useSpace()
  const [view, setView] = useState<View>({ page: 'home' })
  const current = useRef(view)
  const places = useRef(new Map<ProjectId, ProjectPlace>())
  useEffect(() => {
    current.current = view
    if (view.page === 'project') places.current.set(view.projectId, view)
  }, [view])

  const actions = useMemo(() => {
    const openProject = (projectId: ProjectId, choice?: Partial<ProjectPlace>) => {
      // 记录失败只影响排序，不必打断用户。
      api.openProject(projectId).catch(() => {})
      const place = places.current.get(projectId) ?? blank(projectId)
      // 直接去看某一项时列出全部资料，它就不会被上次的筛选挡在列表外面。
      setView(choice ? { ...place, filter: 'all', ...choice } : place)
    }
    return {
      go: setView,
      openProject,
      follow: (from: ProjectId, to: ProjectId) => {
        const { current: view } = current
        if (from !== to && view.page === 'project' && view.projectId === from) openProject(to)
      },
      choose: (choice: Partial<ProjectPlace>) =>
        setView(view => (view.page === 'project' ? { ...view, ...choice } : view)),
    }
  }, [api])
  return useMemo(() => ({ view, ...actions }), [view, actions])
}

function blank(projectId: ProjectId): ProjectPlace {
  return {
    page: 'project',
    projectId,
    tab: 'materials',
    worktreeId: null,
    filter: 'all',
    materialId: null,
    file: null,
    from: null,
    to: null,
    taskId: null,
    bookmarkId: null,
  }
}

/** 一次运行所在的位置。 */
export function placeOfRun(run: RunView): Partial<ProjectPlace> {
  return { tab: 'tasks', taskId: run.taskId, worktreeId: run.worktreeId }
}
