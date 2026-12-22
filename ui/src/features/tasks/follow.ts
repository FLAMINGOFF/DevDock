//! 跟随一次运行的输出。状态另由变化通知送达，见任务页的快照。

import { useEffect, useRef, useState } from 'react'
import { type Failure, toFailure } from '../../bridge/errors'
import { useSpace } from '../../bridge/space'
import type { LogBatch, LogLine, RunId } from '../../bridge/types'

/** 与核心保留的数量一致，更早的内容不再显示。 */
export const MAX_LINES = 2_000
export const MAX_CHARS = 2 * 1024 * 1024

/** 输出太快、来不及读取而省略的部分。 */
export interface Gap {
  seq: number
  missed: number
}

export type Row = LogLine | Gap

export interface Output {
  rows: Row[]
  /** 还没有换行的输出，例如进度。 */
  open: LogLine[]
  /** 开头不再保留的行数。 */
  dropped: number
  /** 运行已经结束，并且全部读完。 */
  finished: boolean
  failure: Failure | null
}

export const EMPTY: Output = { rows: [], open: [], dropped: 0, finished: false, failure: null }

/** 接上新的一批，只保留最近的内容。 */
export function append(before: Output, log: LogBatch): Output {
  const gap: Gap[] = []
  let { dropped } = before
  if (log.missed > 0) {
    const first = log.last - log.lines.length - log.missed + 1
    // 之前没有任何内容时，省略的就是开头。
    if (before.rows.length > 0) gap.push({ seq: first, missed: log.missed })
    else dropped += log.missed
  }
  const rows = [...before.rows, ...gap, ...log.lines]
  let chars = rows.reduce((sum, row) => sum + size(row), 0)
  let start = 0
  // 省略标记不会留在最前面，它的行数并入开头。
  for (let row = rows[start]; row; row = rows[++start]) {
    if (rows.length - start <= MAX_LINES && chars <= MAX_CHARS && !('missed' in row)) break
    dropped += 'missed' in row ? row.missed : 1
    chars -= size(row)
  }
  return { ...before, rows: rows.slice(start), open: log.open, dropped, failure: null }
}

function size(row: Row): number {
  return 'missed' in row ? 0 : row.text.length
}

/**
 * 持续读取，直到运行结束并且输出读完。
 *
 * 每次显示完一批才要下一批，所以输出再快也不会在页面里越积越多，两批之间也留有空闲给其他操作。
 */
export function useOutput(runId: RunId | null): Output {
  const { api } = useSpace()
  const [output, setOutput] = useState(EMPTY)
  const shown = useRef<() => void>(null)
  useEffect(() => shown.current?.(), [output])
  useEffect(() => {
    setOutput(EMPTY)
    if (runId === null) return
    let live = true
    const follow = async () => {
      let [after, seen] = [0, 0]
      while (live) {
        const { run, log, version } = await api.watchRun(runId, after, seen)
        if (!live) return
        const displayed = new Promise<void>(resolve => {
          shown.current = resolve
        })
        const finished = run.end !== null && !log.more
        setOutput(before => ({ ...append(before, log), finished }))
        await displayed
        after = log.last
        seen = version
        if (finished) return
      }
    }
    follow().catch(cause => {
      if (live) setOutput(before => ({ ...before, failure: toFailure(cause) }))
    })
    return () => {
      live = false
    }
  }, [api, runId])
  return output
}
