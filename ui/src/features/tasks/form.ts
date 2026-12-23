//! 编辑任务时，表单文字与模板之间的转换。

import { Failure } from '../../bridge/errors'
import type { Program, TaskDraft, TaskKind, TaskSpec } from '../../bridge/types'

type Json = string | number | boolean | null

/** 表单里的内容，全部是用户看到的文字。 */
export interface Form {
  name: string
  worktreeId: string | null
  kind: TaskKind
  origin: Program['origin']
  program: string
  /** 每行一个参数。 */
  args: string
  cwd: string
  port: string
  checks: boolean
  path: string
  status: string
  /** 每行一个 `字段=值`。 */
  fields: string
  seconds: string
}

export const BLANK: TaskSpec = {
  v: 1,
  kind: 'once',
  program: { origin: 'worktree', path: '' },
  cwd: '.',
  args: [],
}

export function toForm({ name, worktreeId, spec }: TaskDraft): Form {
  const { program, ready } = spec
  return {
    name,
    worktreeId,
    kind: spec.kind,
    origin: program.origin,
    program: program.origin === 'tool' ? program.name : program.path,
    args: spec.args.join('\n'),
    cwd: spec.cwd,
    port: spec.port ? String(spec.port) : '',
    checks: Boolean(ready),
    path: ready?.path ?? '/',
    status: String(ready?.status ?? 200),
    fields: Object.entries(ready?.jsonEquals ?? {})
      .map(([field, value]) => `${field}=${written(value)}`)
      .join('\n'),
    seconds: String((ready?.timeoutMs ?? 15_000) / 1000),
  }
}

/** 还原成模板。这里只查看不懂的内容，其余规则由核心检查。 */
export function toSpec(form: Form): TaskSpec {
  const text = form.program.trim()
  const spec: TaskSpec = {
    v: 1,
    kind: form.kind,
    program:
      form.origin === 'tool'
        ? { origin: 'tool', name: text }
        : { origin: 'worktree', path: slashes(text) },
    cwd: slashes(form.cwd.trim()) || '.',
    args: lines(form.args),
  }
  // 没有端口也就没有可以检查的地址，表单里同样不再显示这一项。
  if (form.kind === 'once' || form.port.trim() === '') return spec
  spec.port = whole(form.port, '端口', 65535)
  if (form.checks) {
    spec.ready = {
      type: 'http',
      path: form.path.trim(),
      status: whole(form.status, '状态码', 599),
      jsonEquals: Object.fromEntries(lines(form.fields).map(field)),
      timeoutMs: whole(form.seconds, '等待时间', 600) * 1000,
    }
  }
  return spec
}

/** 参数按原样传递，只去掉空行。 */
function lines(text: string): string[] {
  return text.split(/\r?\n/).filter(line => line !== '')
}

/** 模板里统一用 `/`，这样换到别的系统也能读。 */
function slashes(path: string): string {
  return path.replaceAll('\\', '/').replace(/^\.\/(?=.)/, '')
}

function invalid(message: string): Failure {
  return new Failure({ code: 'INVALID_INPUT', message, retryable: false, context: {} })
}

function whole(text: string, name: string, most: number): number {
  const value = Number(text)
  if (text.trim() === '' || !Number.isInteger(value) || value < 1 || value > most) {
    throw invalid(`${name}需要是 1 到 ${most} 之间的整数。`)
  }
  return value
}

function field(line: string): [string, Json] {
  const at = line.indexOf('=')
  if (at < 1) throw invalid(`「${line}」不是「字段=值」的写法。`)
  return [line.slice(0, at).trim(), parsed(line.slice(at + 1).trim())]
}

/** 数字、true、false 和 null 按 JSON 理解，其余是文字。文字恰好像数字时写上引号。 */
function parsed(text: string): Json {
  try {
    const value: unknown = JSON.parse(text)
    if (value === null || typeof value !== 'object') return value as Json
  } catch {
    // 不是 JSON，就是普通文字。
  }
  return text
}

function written(value: Json): string {
  if (typeof value === 'string' && parsed(value) === value) return value
  return JSON.stringify(value)
}
