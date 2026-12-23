//! 当前的数据空间，以及读取它的查询。

import { type QueryClient, type QueryKey, useQuery, useQueryClient } from '@tanstack/react-query'
import { createContext, type ReactNode, useContext, useEffect, useMemo } from 'react'
import { type Commands, commandsFor, machine, type Space } from './commands'
import type { Change, MaterialId, ProjectId, RootId, WorktreeId, WorktreeView } from './types'

interface SpaceValue {
  space: Space
  api: Commands
}

const SpaceContext = createContext<SpaceValue | null>(null)

export function SpaceProvider({ space, children }: { space: Space; children: ReactNode }) {
  const value = useMemo(() => ({ space, api: commandsFor(space) }), [space])
  return <SpaceContext value={value}>{children}</SpaceContext>
}

export function useSpace(): SpaceValue {
  const value = useContext(SpaceContext)
  if (!value) throw new Error('缺少 SpaceProvider')
  return value
}

export function useOverview() {
  const { space, api } = useSpace()
  return useQuery({ queryKey: [space, 'overview'], queryFn: api.overview })
}

export function useReport(rootId: RootId) {
  const { space, api } = useSpace()
  return useQuery({
    queryKey: [space, 'report', rootId],
    queryFn: () => api.scanReport(rootId),
  })
}

export function useProject(projectId: ProjectId) {
  const { space, api } = useSpace()
  return useQuery({
    queryKey: [space, 'project', projectId, 'view'],
    queryFn: () => api.getProject(projectId),
  })
}

export function useMaterial(projectId: ProjectId, materialId: MaterialId) {
  const { space, api } = useSpace()
  return useQuery({
    queryKey: [space, 'project', projectId, 'material', materialId],
    queryFn: () => api.getMaterial(projectId, materialId),
  })
}

/** 只有数量，足够显示在工作树列表里。 */
export function useWorktreeStatus(projectId: ProjectId, tree: WorktreeView) {
  const { space, api } = useSpace()
  return useQuery({
    queryKey: [space, 'project', projectId, 'status', tree.id],
    queryFn: () => api.worktreeStatus(projectId, tree.id),
    enabled: tree.presence === 'present',
  })
}

export function useLocalChanges(projectId: ProjectId, worktreeId: WorktreeId) {
  const { space, api } = useSpace()
  return useQuery({
    queryKey: [space, 'project', projectId, 'local', worktreeId],
    queryFn: () => api.localChanges(projectId, worktreeId),
  })
}

export function useHistory(projectId: ProjectId, worktreeId: WorktreeId | null, limit: number) {
  const { space, api } = useSpace()
  return useQuery({
    queryKey: [space, 'project', projectId, 'history', worktreeId, limit],
    queryFn: () => api.history(projectId, worktreeId, limit),
  })
}

export function useTasks(projectId: ProjectId) {
  const { space, api } = useSpace()
  return useQuery({
    queryKey: [space, 'project', projectId, 'tasks'],
    queryFn: () => api.taskBoard(projectId),
  })
}

/** 正在进行的全部运行，先启动的在前。 */
export function useActiveRuns() {
  const { space, api } = useSpace()
  return useQuery({ queryKey: [space, 'runs'], queryFn: api.activeRuns })
}

export function useTools() {
  return useQuery({ queryKey: ['tools'], queryFn: machine.tools })
}

/** 一条变化通知影响哪些查询。 */
export function affectedBy(space: Space, change: Change): QueryKey[] {
  // 移除工作区的预览要数项目、书签、任务和资料关联，其中任何一种变了都要重新读取。
  const removal = [space, 'usage']
  switch (change.kind) {
    case 'catalog':
      // 扫描结果只列现在还登记着的项目和位置。
      return [[space, 'overview'], [space, 'report'], [space, 'search'], [space, 'resume'], removal]
    case 'project':
      return [[space, 'project', change.projectId], [space, 'resume'], removal]
    case 'worktree':
      return ['status', 'local'].map(part => [
        space,
        'project',
        change.projectId,
        part,
        change.worktreeId,
      ])
    case 'tasks':
      return [
        [space, 'project', change.projectId, 'tasks'],
        [space, 'runs'],
        [space, 'resume'],
        removal,
      ]
    case 'scan': {
      const listed = [
        [space, 'overview'],
        [space, 'report', change.rootId],
      ]
      // 扫描会重新匹配资料，也会发现目录移走，所以结束后正在看的项目也要更新。
      return change.running ? listed : [...listed, [space, 'project'], removal]
    }
  }
}

/**
 * 重新读取符合条件的查询。
 *
 * 第一次读取还没有返回的查询，react-query 会沿用那一次，得到的可能是变化之前的内容。所以等它返回
 * 之后再读一次。
 */
function reread(client: QueryClient, queryKey: QueryKey) {
  const first = client
    .getQueryCache()
    .findAll({ queryKey, fetchStatus: 'fetching' })
    .filter(query => query.state.data === undefined)
  void client.invalidateQueries({ queryKey })
  for (const query of first) {
    const again = () => client.invalidateQueries({ queryKey: query.queryKey, exact: true })
    query.promise?.then(again, again)
  }
}

/**
 * 接收变化通知并重新读取受影响的部分。
 *
 * 通知带连续的序号。出现缺口说明丢过通知，此时重新读取全部内容。
 */
export function useLiveUpdates(ready: boolean) {
  const { space, api } = useSpace()
  const client = useQueryClient()
  useEffect(() => {
    if (!ready) return
    let live = true
    let last: number | undefined
    const refreshAll = () => reread(client, [space])
    api
      .subscribe(({ seq, change }) => {
        if (!live) return
        const missed = last !== undefined && seq !== last + 1
        last = seq
        if (missed) return refreshAll()
        for (const queryKey of affectedBy(space, change)) reread(client, queryKey)
      })
      // 订阅生效前的变化不会补发，所以再完整读取一次。
      .then(() => live && refreshAll())
      .catch(() => {})
    return () => {
      live = false
    }
  }, [api, client, ready, space])
}
