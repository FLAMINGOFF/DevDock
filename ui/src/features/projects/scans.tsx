//! 由界面发起的扫描。离开扫描结果页后继续进行，回来时进度还在。

import { useMutation } from '@tanstack/react-query'
import { createContext, type ReactNode, useCallback, useContext, useMemo, useState } from 'react'
import { useNavigation } from '../../app/navigation'
import { type Failure, toFailure } from '../../bridge/errors'
import { useSpace } from '../../bridge/space'
import type { RootId, RootView } from '../../bridge/types'
import { Time } from '../../components/bits'

interface Scan {
  /** 正在进行时已经看过多少内容。 */
  progress: { folders: number; projects: number } | null
  failure: Failure | null
}

interface ScansValue {
  /** 最近一次由界面发起的扫描。 */
  of: (rootId: RootId) => Scan | undefined
  start: (rootId: RootId) => void
}

const ScansContext = createContext<ScansValue | null>(null)

export function ScansProvider({ children }: { children: ReactNode }) {
  const { api } = useSpace()
  const [scans, setScans] = useState<Record<RootId, Scan>>({})

  const start = useCallback(
    (rootId: RootId) => {
      const set = (scan: Partial<Scan>) =>
        setScans(scans => ({ ...scans, [rootId]: { progress: null, failure: null, ...scan } }))
      set({})
      api
        .scanRoot(rootId, event => event.kind === 'progress' && set({ progress: event }))
        // 报告由扫描结束的通知触发读取，不用这里的返回值：它可能已经被更新的一轮取代。
        .then(() => set({}))
        .catch(cause => {
          const failure = toFailure(cause)
          set(failure.code === 'CANCELLED' ? {} : { failure })
        })
    },
    [api],
  )
  const value = useMemo(() => ({ of: (rootId: RootId) => scans[rootId], start }), [scans, start])
  return <ScansContext value={value}>{children}</ScansContext>
}

export function useScans(): ScansValue {
  const value = useContext(ScansContext)
  if (!value) throw new Error('缺少 ScansProvider')
  return value
}

/** 这个工作区上次什么时候完整扫描过。有目录没有读到，或者中途停止的都不算。 */
export function LastCompleteScan({ root }: { root: RootView }) {
  if (root.scannedMs === null) return <span>还没有完整扫描过</span>
  return (
    <span>
      上次完整扫描：
      <Time ms={root.scannedMs} />
    </span>
  )
}

/** 选择工作区并立即扫描。 */
export function useAddRoot() {
  const { api } = useSpace()
  const { go } = useNavigation()
  const { start } = useScans()
  return useMutation({
    mutationFn: api.pickRoot,
    onSuccess: rootId => {
      if (rootId === null) return
      start(rootId)
      go({ page: 'scan', rootId })
    },
  })
}
