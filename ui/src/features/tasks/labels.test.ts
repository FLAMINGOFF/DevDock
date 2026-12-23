import { expect, test } from 'vitest'
import type { RunEnd, RunSummary } from '../../bridge/types'
import { run } from '../../test/fixtures'
import { elapsed, endReason, endState, runState } from './labels'

function end(change: Partial<RunEnd>): RunEnd {
  return { endedMs: 0, outcome: 'failed', exitCode: null, error: null, ...change }
}

test('进程在运行不等于服务已就绪', () => {
  expect(runState(run()).label).toBe('运行中 · 等待就绪')
  expect(runState(run({ health: { state: 'failed', reason: '' } })).label).toBe('运行中 · 未就绪')
  expect(runState(run({ health: null })).label).toBe('运行中')
  expect(runState(run({ phase: 'ready' })).label).toBe('已就绪')
})

test('服务自己退出不算成功', () => {
  const zero = end({ exitCode: 0, error: 'SERVICE_EXITED' })
  expect(endState(zero).label).toBe('意外退出')
  expect(endState(end({ exitCode: 1 })).label).toBe('失败')
  expect(endState(end({ error: 'LAUNCH_FAILED' })).label).toBe('没有启动')
})

test('退出码按 Windows 的习惯解释', () => {
  expect(endReason(end({ exitCode: 3 }))).toBe('退出码 3')
  expect(endReason(end({ exitCode: -1073741819 }))).toBe('退出码 0xC0000005，访问了无效的内存')
  expect(endReason(end({ exitCode: -1 }))).toBe('退出码 0xFFFFFFFF')
  expect(endReason(end({}))).toBe('被系统信号结束，没有退出码')
  expect(endReason(end({ outcome: 'stopped', exitCode: 1 }))).toBeNull()
})

test('没有启动起来，或者不知道何时结束，都没有用时', () => {
  const time = (change: Partial<RunEnd> | null) => {
    const summary = { startedMs: 1_000, end: change && end({ endedMs: 66_000, ...change }) }
    return elapsed(summary as RunSummary)
  }
  expect(time({ exitCode: 1 })).toBe('1 分 5 秒')
  expect(time({ outcome: 'stopped' })).toBe('1 分 5 秒')
  expect(time({ error: 'LAUNCH_FAILED' })).toBeNull()
  expect(time({ outcome: 'interrupted' })).toBeNull()
  expect(time(null)).toBeNull()
})
