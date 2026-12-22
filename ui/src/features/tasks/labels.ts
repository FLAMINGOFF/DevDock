//! 任务和运行的说法。

import type { RunEnd, RunSummary, RunView, TaskKind } from '../../bridge/types'
import type { Tone } from '../../components/bits'
import { duration } from '../../components/format'

export const KINDS: Record<TaskKind, string> = { once: '一次性任务', service: '常驻服务' }

interface State {
  label: string
  tone?: Tone
}

export function runState(run: RunView): State {
  switch (run.phase) {
    case 'running':
      if (run.health?.state === 'failed') return { label: '运行中 · 未就绪', tone: 'warn' }
      if (run.health?.state === 'waiting') return { label: '运行中 · 等待就绪', tone: 'strong' }
      return { label: '运行中', tone: 'strong' }
    case 'ready':
      return { label: '已就绪', tone: 'yes' }
    case 'stopping':
      return run.stopping === 'unresponsive'
        ? { label: '没有响应停止请求', tone: 'warn' }
        : { label: '正在停止', tone: 'strong' }
    case 'ended':
      return endState(run.end)
  }
}

export function endState(end: RunEnd | null): State {
  switch (end?.outcome) {
    case 'succeeded':
      return { label: '成功', tone: 'yes' }
    case 'failed':
      if (end.error === 'LAUNCH_FAILED') return { label: '没有启动', tone: 'no' }
      // 当时是不是常驻服务由结果说明。任务的类型之后可能改过。
      return { label: end.error === 'SERVICE_EXITED' ? '意外退出' : '失败', tone: 'no' }
    case 'stopped':
      return { label: '已停止' }
    case 'interrupted':
      return { label: '已中断', tone: 'warn' }
    default:
      return { label: '运行中', tone: 'strong' }
  }
}

/** Windows 程序异常结束时常见的退出码。 */
const CRASHES: Record<string, string> = {
  C0000005: '访问了无效的内存',
  C000013A: '被 Ctrl+C 或关闭窗口中断',
  C0000135: '缺少运行所需的 DLL',
  C0000139: 'DLL 版本不匹配',
  C0000142: 'DLL 初始化失败',
  C00000FD: '堆栈溢出',
  C0000409: '程序检测到严重错误后中止',
}

/** 结束的原因。主动停止时退出码没有意义，不显示。 */
export function endReason({ outcome, exitCode, error }: RunEnd): string | null {
  if (outcome === 'stopped') return null
  if (outcome === 'interrupted') return 'DevDock 没有正常退出，不知道后来的结果'
  if (error === 'LAUNCH_FAILED') return '系统没有启动这个程序'
  if (exitCode === null) return '被系统信号结束，没有退出码'
  if (exitCode >= 0) return `退出码 ${exitCode}`
  const code = (exitCode >>> 0).toString(16).toUpperCase()
  const meaning = CRASHES[code]
  return `退出码 0x${code}${meaning ? `，${meaning}` : ''}`
}

/** 运行了多久。没有启动起来，或者不知道何时结束时为空。 */
export function elapsed({ startedMs, end }: RunSummary): string | null {
  if (!end || end.outcome === 'interrupted' || end.error === 'LAUNCH_FAILED') return null
  return duration(end.endedMs - startedMs)
}
