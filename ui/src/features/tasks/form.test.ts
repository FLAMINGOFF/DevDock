import { expect, test } from 'vitest'
import type { TaskDraft, TaskSpec } from '../../bridge/types'
import { type Form, toForm, toSpec } from './form'

const service: TaskSpec = {
  v: 1,
  kind: 'service',
  program: { origin: 'worktree', path: 'bin/harbor.exe' },
  cwd: '.',
  args: ['demo', '-fast', '-listen', '127.0.0.1:{port}'],
  port: 8080,
  ready: {
    type: 'http',
    path: '/health',
    status: 200,
    jsonEquals: { service: 'HarborAPI', status: 'ok', retries: 3, build: '7', warm: true },
    timeoutMs: 15_000,
  },
}

function form(change: Partial<Form> = {}, spec: TaskSpec = service): Form {
  const draft: TaskDraft = { seen: null, projectId: 'harbor', worktreeId: null, name: '', spec }
  return { ...toForm(draft), ...change }
}

test('模板经过表单不会改变', () => {
  expect(form().fields).toBe('service=HarborAPI\nstatus=ok\nretries=3\nbuild="7"\nwarm=true')
  expect(toSpec(form())).toEqual(service)
})

test('参数每行一个，除了空行都按原样保留', () => {
  const args = 'test\r\n\r\n./...\n-run=甲 乙\n "引号" '
  expect(toSpec(form({ args })).args).toEqual(['test', './...', '-run=甲 乙', ' "引号" '])
})

test('位置可以按 Windows 的习惯书写', () => {
  const spec = toSpec(form({ program: '.\\bin\\harbor.exe', cwd: '' }))
  expect(spec.program).toEqual({ origin: 'worktree', path: 'bin/harbor.exe' })
  expect(spec.cwd).toBe('.')
  expect(toSpec(form({ cwd: 'cmd\\harbor' })).cwd).toBe('cmd/harbor')
})

test('一次性任务不带端口和检查', () => {
  const spec = toSpec(form({ kind: 'once', origin: 'tool', program: 'go', args: 'test' }))
  expect(spec).toEqual({
    v: 1,
    kind: 'once',
    program: { origin: 'tool', name: 'go' },
    cwd: '.',
    args: ['test'],
  })
})

test('清空端口之后不再检查就绪', () => {
  const { port: _, ready: __, ...rest } = service
  expect(toSpec(form({ port: ' ', args: 'demo' }))).toEqual({ ...rest, args: ['demo'] })
})

test('填写不对时说明是哪一项', () => {
  expect(() => toSpec(form({ port: '八千' }))).toThrow('端口需要是 1 到 65535 之间的整数。')
  expect(() => toSpec(form({ seconds: '0' }))).toThrow('等待时间')
  expect(() => toSpec(form({ fields: 'ok' }))).toThrow('「ok」不是「字段=值」的写法。')
})
