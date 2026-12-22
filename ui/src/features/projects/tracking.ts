//! 正在显示的项目如何保持最新。

import { useQuery, useQueryClient } from '@tanstack/react-query'
import { useEffect, useState } from 'react'
import { type Failure, toFailure } from '../../bridge/errors'
import { useSpace } from '../../bridge/space'
import type { ProjectId, WorktreeId } from '../../bridge/types'

/**
 * 打开项目、窗口重新获得焦点或手动刷新时，请核心重新核对。
 *
 * 返回仓库最终归属的项目。核对到的变化经由变化通知送达，不在这里处理。
 */
export function useRepositoryCheck(projectId: ProjectId, allowed: boolean) {
  const { space, api } = useSpace()
  const client = useQueryClient()
  const reread = () => client.invalidateQueries({ queryKey: [space, 'project', projectId] })
  return useQuery({
    queryKey: [space, 'check', projectId, allowed],
    queryFn: async () => {
      if (allowed) {
        try {
          return await api.refreshProject(projectId)
        } catch (cause) {
          // 核对失败时没有通知，但目录可能已经移走，仍要重新读取。
          void reread()
          throw cause
        }
      }
      void reread()
      return projectId
    },
    refetchOnWindowFocus: 'always',
    gcTime: 0,
  })
}

let queue: Promise<unknown> = Promise.resolve()

/** 依次执行。命令在 Rust 端并行处理，不排队的话较早的停止可能晚于新的监听。 */
function inOrder<T>(task: () => Promise<T>): Promise<T> {
  const result = queue.then(task)
  queue = result.catch(() => {})
  return result
}

/** 监听正在显示的目录。返回不能监听的原因，此时只能手动刷新。 */
export function useWatch(
  projectId: ProjectId,
  worktreeId: WorktreeId | null,
  enabled: boolean,
): Failure | null {
  const { api } = useSpace()
  const [failure, setFailure] = useState<Failure | null>(null)
  useEffect(() => {
    if (!enabled) return
    let current = true
    setFailure(null)
    inOrder(() => api.watchProject(projectId, worktreeId)).catch(cause => {
      if (current) setFailure(toFailure(cause))
    })
    return () => {
      current = false
      inOrder(api.unwatchProject).catch(() => {})
    }
  }, [api, projectId, worktreeId, enabled])
  return failure
}
