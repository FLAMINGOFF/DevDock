import type { ReactNode } from 'react'
import type { LineCount } from '../bridge/types'
import { ago, count, exactTime } from './format'

export type Tone = 'yes' | 'strong' | 'warn' | 'no'

/** 简短的状态标记。 */
export function Tag({ tone, children }: { tone?: Tone; children: ReactNode }) {
  return <span className={tone ? `tag ${tone}` : 'tag'}>{children}</span>
}

export function Time({ ms }: { ms: number }) {
  return (
    <time dateTime={new Date(ms).toISOString()} title={exactTime(ms)}>
      {ago(ms)}
    </time>
  )
}

/** 新增与删除的行数。二进制文件没有行数。 */
export function Lines({ lines }: { lines: LineCount | null }) {
  if (!lines) return <span className="cap">二进制</span>
  return (
    <span className="lines">
      <span className="yes">+{count(lines.added)}</span>
      <span className="no">−{count(lines.deleted)}</span>
    </span>
  )
}

export function Loading({ children = '正在读取…' }: { children?: ReactNode }) {
  return (
    <p className="cap loading" role="status">
      {children}
    </p>
  )
}
