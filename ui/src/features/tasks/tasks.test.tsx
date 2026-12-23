import { act, fireEvent, screen, waitFor, within } from '@testing-library/react'
import { expect, test } from 'vitest'
import type {
  LogBatch,
  LogLine,
  RunEnd,
  RunFrame,
  RunSummary,
  RunView,
  TaskView,
} from '../../bridge/types'
import { Desk, failure } from '../../test/desk'
import { card, NOW, overview, preview, project, run, task, tree } from '../../test/fixtures'

const PROGRAM = '.\\bin\\harbor.exe demo -listen 127.0.0.1'

function withTasks(...tasks: TaskView[]): Desk {
  const desk = new Desk()
  desk.board = { tasks, suggestions: [], scripts: [] }
  desk.on('watch_run', () => new Promise(() => {}))
  return desk
}

/** 打开项目的任务页。 */
async function open(desk: Desk) {
  const user = desk.open()
  const rail = await screen.findByRole('navigation', { name: '项目与书签' })
  await user.click(within(rail).getByRole('button', { name: 'Harbor' }))
  await user.click(await screen.findByRole('button', { name: '任务与服务' }))
  return user
}

/** 核心登记了新的运行状态。 */
async function running(desk: Desk, view: RunView | null, change: Partial<TaskView> = {}) {
  desk.board = { ...desk.board, tasks: [task({ run: view, ...change })] }
  await desk.tell({ kind: 'tasks', projectId: 'harbor' })
}

/** 已经结束的一次运行。 */
function past(change: Partial<RunSummary> = {}, end: Partial<RunEnd> = {}): RunSummary {
  return {
    id: 'run',
    taskName: '启动演示',
    taskRevision: 1,
    directory: 'D:\\work\\Harbor',
    startedMs: NOW,
    end: { endedMs: NOW + 65_000, outcome: 'succeeded', exitCode: 0, error: null, ...end },
    hasOutput: true,
    ...change,
  }
}

function log(change: Partial<LogBatch> = {}): LogBatch {
  return { lines: [], open: [], missed: 0, last: 0, more: false, ...change }
}

/** 从 `first` 开始的连续几行。 */
function lines(first: number, count: number): LogLine[] {
  return Array.from({ length: count }, (_, index) => {
    const seq = first + index
    return { seq, stream: 'stdout', text: `第 ${seq} 行`, cut: false }
  })
}

/** 逐批交出状态和输出，像核心那样等页面来取。 */
function feed(desk: Desk) {
  const waiting: ((frame: RunFrame) => void)[] = []
  const ready: RunFrame[] = []
  let version = 0
  desk.on('watch_run', () => {
    const next = ready.shift()
    return next ?? new Promise<RunFrame>(resolve => waiting.push(resolve))
  })
  return async (view: RunView, batch: LogBatch) => {
    version += 1
    const frame = { run: view, log: batch, version }
    await act(async () => {
      const next = waiting.shift()
      if (next) next(frame)
      else ready.push(frame)
    })
  }
}

test('核对过命令和目录之后才启动，双击也只启动一次', async () => {
  const desk = withTasks(task())
  desk.on('prepare_run', () => preview())
  let started = (_: RunView) => {}
  desk.on('start_run', () => new Promise(resolve => (started = resolve)))
  const user = await open(desk)
  await user.click(await screen.findByRole('button', { name: '启动…' }))
  const dialog = screen.getByRole('dialog', { name: '启动「启动演示」？' })
  expect(await within(dialog).findByText(`${PROGRAM}:8080`)).toBeVisible()
  expect(within(dialog).getByText('D:\\work\\Harbor')).toBeVisible()
  // 第一次运行时完整内容是展开的。
  expect(within(dialog).getByText('D:\\work\\Harbor\\bin\\harbor.exe')).toBeVisible()
  expect(within(dialog).getByText('GET http://localhost:8080/health → 200')).toBeVisible()
  expect(desk.got('start_run')).toEqual([])

  await user.dblClick(within(dialog).getByRole('button', { name: '启动' }))
  expect(desk.got('start_run')).toEqual([{ space: 'local', planId: 'plan' }])
  await act(async () => started(run()))
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
})

test('端口被占用时说明是谁，可以只为这一次换端口', async () => {
  const desk = withTasks(task())
  desk.on('prepare_run', ({ port }) =>
    port === 8081
      ? preview({
          planId: 'other',
          command: `${PROGRAM}:8081`,
          port: { number: 8081, adjustable: true },
        })
      : preview({
          planId: null,
          blocker: {
            kind: 'portBusy',
            port: 8080,
            occupant: { by: 'program', name: 'node.exe' },
            suggestion: 8081,
          },
        }),
  )
  desk.on('start_run', () => run({ port: 8081 }))
  const user = await open(desk)
  await user.click(await screen.findByRole('button', { name: '启动…' }))
  expect(await screen.findByRole('alert')).toHaveTextContent(
    '端口 8080 已被其他程序 node.exe 占用，DevDock 不会结束它，任务没有启动。',
  )
  expect(screen.getByRole('button', { name: '启动' })).toBeDisabled()
  // 正在输入的内容让位给选中的建议。
  await user.type(screen.getByLabelText(/^端口/), '号')
  await user.click(screen.getByRole('button', { name: '改用 8081' }))
  expect(await screen.findByText(`${PROGRAM}:8081`)).toBeVisible()
  expect(screen.getByLabelText(/^端口/)).toHaveValue('8081')
  await user.click(screen.getByRole('button', { name: '启动' }))
  await waitFor(() => expect(desk.got('start_run')[0]).toMatchObject({ planId: 'other' }))
})

test('输入端口的过程中不能启动', async () => {
  const desk = withTasks(task())
  desk.on('prepare_run', ({ port }) =>
    preview({ planId: `plan-${port}`, port: { number: port ?? 8080, adjustable: true } }),
  )
  desk.on('start_run', () => run())
  const user = await open(desk)
  await user.click(await screen.findByRole('button', { name: '启动…' }))
  const field = await screen.findByLabelText(/^端口/)
  await user.clear(field)
  expect(screen.getByText('端口需要在 1 到 65535 之间。')).toBeVisible()
  await user.type(field, '9000{Enter}')
  expect(desk.got('start_run')).toEqual([])
  await waitFor(() => expect(screen.getByRole('button', { name: '启动' })).toBeEnabled())
  // 核对完之后光标还在原处，可以接着改。
  expect(field).toHaveFocus()
  await user.click(screen.getByRole('button', { name: '启动' }))
  await waitFor(() => expect(desk.got('start_run')[0]).toMatchObject({ planId: 'plan-9000' }))
  expect(desk.got('prepare_run').map(call => call.port)).toEqual([null, 9000])
})

test('预览之后有变化就重新核对，不会直接启动', async () => {
  const desk = withTasks(task())
  desk.on('prepare_run', () => preview({ familiar: true }))
  desk.on('start_run', () => {
    desk.on('prepare_run', () => preview({ planId: 'fresh', args: ['demo', '-fast'] }))
    throw failure('PLAN_CHANGED', '任务、目录或程序在预览之后有变化，请重新核对。')
  })
  const user = await open(desk)
  await user.click(await screen.findByRole('button', { name: '启动…' }))
  await screen.findByText('和上次启动时相同')
  await user.click(screen.getByRole('button', { name: '启动' }))
  expect(await screen.findByRole('alert')).toHaveTextContent('请重新核对')
  expect(await screen.findByText('-fast')).toBeVisible()
  expect(desk.got('start_run')).toHaveLength(1)
})

test('第一次使用本机工具时由用户确认位置，之后可以改用另一个', async () => {
  const found = 'C:\\Program Files\\Go\\bin\\go.exe'
  const other = 'D:\\sdk\\go\\bin\\go.exe'
  const desk = withTasks(
    task({
      spec: { v: 1, kind: 'once', program: { origin: 'tool', name: 'go' }, cwd: '.', args: [] },
    }),
  )
  desk.on('prepare_run', () =>
    preview({ planId: null, program: null, blocker: { kind: 'unknownTool', name: 'go', found } }),
  )
  desk.on('use_found_tool', () => {
    desk.on('prepare_run', () => preview({ program: { path: found, modifiedMs: NOW } }))
  })
  const user = await open(desk)
  await user.click(await screen.findByRole('button', { name: '运行…' }))
  expect(await screen.findByRole('alert')).toHaveTextContent(`请确认它的位置：${found}`)
  await user.click(screen.getByRole('button', { name: '使用这个位置' }))
  await waitFor(() => expect(screen.getByRole('button', { name: '运行' })).toBeEnabled())
  // 页面不传路径，由核心自己再找一遍。
  expect(desk.got('use_found_tool')).toEqual([{ space: 'local', name: 'go' }])

  desk.on('pick_tool', () => {
    desk.on('prepare_run', () => preview({ program: { path: other, modifiedMs: NOW } }))
    return true
  })
  await user.click(screen.getByRole('button', { name: '改用其他程序…' }))
  expect(await screen.findByText(other)).toBeVisible()
})

test('进程、端口和就绪分开显示，输出省略了多少行要说明', async () => {
  const desk = withTasks(task({ run: run() }))
  const next = feed(desk)
  await open(desk)
  const sheet = await screen.findByRole('region', { name: '启动演示' })
  expect(within(sheet).getByText('运行中 · 等待就绪')).toBeVisible()
  expect(within(sheet).getByText('还没有监听')).toBeVisible()

  const line = { seq: 1, stream: 'stdout' as const, text: '正在监听', cut: false }
  await next(run(), log({ lines: [line], last: 1 }))
  const second = { ...line, seq: 1202, text: '第二批' }
  await next(run(), log({ lines: [second], missed: 1200, last: 1202 }))
  expect(screen.getByRole('log')).toHaveTextContent('正在监听输出太快，这里省略了 1,200 行第二批')
  // 从上次读到的位置继续要。
  expect(desk.got('watch_run').map(call => call.after)).toEqual([0, 1, 1202])

  const reason = '端口 8080 由其他程序监听，没有向它发送检查请求。'
  await running(desk, run({ listening: 'foreign', health: { state: 'failed', reason } }))
  expect(await within(sheet).findByText('由其他程序监听', { selector: '.tag' })).toBeVisible()
  expect(within(sheet).getByText('运行中 · 未就绪')).toBeVisible()
  expect(within(sheet).queryByRole('button', { name: '在浏览器打开' })).toBeNull()

  const url = 'http://127.0.0.1:8080/'
  const health = { state: 'passed' } as const
  await running(desk, run({ phase: 'ready', listening: 'owned', health, url }))
  expect(await within(sheet).findByText('已就绪')).toBeVisible()
  expect(within(sheet).getByRole('button', { name: '在浏览器打开' })).toBeVisible()
})

test('显示完一批输出之后才要下一批', async () => {
  const desk = withTasks(task({ run: run() }))
  const shown: (string | null)[] = []
  desk.on('watch_run', ({ after }) => {
    shown.push(screen.getByRole('log').textContent)
    if (after === 2) return new Promise(() => {})
    const batch = log({ lines: lines(after + 1, 1), last: after + 1 })
    return { run: run(), log: batch, version: after + 1 }
  })
  await open(desk)
  await waitFor(() => expect(shown).toEqual(['还没有输出', '第 1 行', '第 1 行第 2 行']))
})

test('向上翻看时输出停住，回到最新再继续跟随', async () => {
  const desk = withTasks(task({ run: run() }))
  const next = feed(desk)
  const user = await open(desk)
  await next(run(), log({ lines: lines(1, 500), last: 500 }))
  const box = screen.getByRole('log')
  expect(within(box).getByText('第 500 行')).toBeInTheDocument()
  expect(within(box).queryByText('第 1 行')).toBeNull()

  // jsdom 不排版，由测试给出高度。
  Object.defineProperties(box, { clientHeight: { value: 300 }, scrollHeight: { value: 4000 } })
  fireEvent.scroll(box, { target: { scrollTop: 3700 } })
  expect(screen.queryByRole('button', { name: '回到最新' })).toBeNull()
  fireEvent.scroll(box, { target: { scrollTop: 2000 } })
  expect(within(box).getByText('第 1 行')).toBeInTheDocument()
  await next(run(), log({ lines: lines(501, 1), last: 501 }))
  expect(within(box).queryByText('第 501 行')).toBeNull()
  expect(box.scrollTop).toBe(2000)

  await user.click(screen.getByRole('button', { name: '回到最新' }))
  expect(within(box).getByText('第 501 行')).toBeInTheDocument()
  expect(box.scrollTop).toBe(4000)
})

test('没有响应停止请求时，由用户决定是否强制结束', async () => {
  const desk = withTasks(task({ run: run({ phase: 'ready' }) }))
  desk.on('stop_run', () => {})
  const user = await open(desk)
  await user.click(await screen.findByRole('button', { name: '停止' }))
  expect(desk.got('stop_run')).toEqual([{ space: 'local', runId: 'run', force: false }])
  await running(desk, run({ phase: 'stopping', stopping: 'asked' }))
  expect(await screen.findByRole('button', { name: '正在停止…' })).toBeDisabled()
  expect(screen.queryByRole('button', { name: '强制结束' })).toBeNull()

  await running(desk, run({ phase: 'stopping', stopping: 'unresponsive' }))
  await user.click(await screen.findByRole('button', { name: '强制结束' }))
  expect(desk.got('stop_run').at(-1)).toMatchObject({ force: true })
})

test('结束后保留输出，说明原因和一并结束的程序', async () => {
  const desk = withTasks(task({ run: run() }))
  const next = feed(desk)
  const user = await open(desk)
  await screen.findByRole('button', { name: '停止' })
  const summary = past({}, { outcome: 'failed', exitCode: 2 })
  const last = run({
    phase: 'ended',
    listening: null,
    health: null,
    end: summary.end,
    leftovers: ['node.exe'],
  })
  const line = { seq: 1, stream: 'stderr' as const, text: '端口打不开', cut: false }
  await next(last, log({ lines: [line], last: 1 }))
  await running(desk, last, { history: [summary] })
  expect(await screen.findByText('退出码 2', { selector: 'p > span' })).toBeVisible()
  expect(screen.getByText('用时 1 分 5 秒', { selector: 'p > span' })).toBeVisible()
  expect(screen.getByText(/它启动的 node.exe 还在运行，已经一并结束/)).toBeVisible()
  expect(screen.getByRole('log')).toHaveTextContent('端口打不开')
  // 已经结束并读完，不再要下一批。
  expect(desk.got('watch_run')).toHaveLength(1)
  await user.click(screen.getByText('最近 1 次运行'))
  expect(screen.getByText('第 1 版')).toBeVisible()
})

test('运行期间显示的是启动时的命令、目录和检查，停下来之后才是任务现在的', async () => {
  const old = task()
  const now = {
    revision: 2,
    worktreeId: 'hotfix',
    directory: 'D:\\work\\Harbor-hotfix',
    command: '.\\bin\\harbor.exe serve',
    spec: { ...old.spec, v: 1, kind: 'once', port: null, ready: null, args: ['serve'] },
  } as Partial<TaskView>
  const desk = withTasks(old)
  await open(desk)
  const sheet = await screen.findByRole('region', { name: '启动演示' })
  const active = run({ phase: 'ready', listening: 'owned', health: { state: 'passed' } })
  await running(desk, active, now)
  expect(await within(sheet).findByText(/正在运行的仍是第 1 版/)).toBeVisible()
  expect(within(sheet).getByText('GET /health')).toBeVisible()
  expect(within(sheet).getByText('符合')).toBeVisible()
  expect(within(sheet).getByText('常驻服务')).toBeVisible()
  expect(within(sheet).getByText(`${PROGRAM}:8080`)).toBeVisible()
  expect(within(sheet).getByText('D:\\work\\Harbor')).toBeVisible()
  expect(within(sheet).queryByText('.\\bin\\harbor.exe serve')).toBeNull()

  const summary = past({}, { outcome: 'stopped', exitCode: null })
  await running(desk, run({ phase: 'ended', end: summary.end }), { ...now, history: [summary] })
  expect(await within(sheet).findByText('.\\bin\\harbor.exe serve')).toBeVisible()
  expect(within(sheet).getByText('一次性任务')).toBeVisible()
  expect(within(sheet).getByText('D:\\work\\Harbor-hotfix')).toBeVisible()
  expect(within(sheet).queryByText(/正在运行的仍是/)).toBeNull()
  expect(within(sheet).getByRole('button', { name: '运行…' })).toBeVisible()
})

test('没有启动起来的这一次不会配上以前的输出，以前的在历史里看', async () => {
  const before = past({ id: 'before' })
  const lost = past({ id: 'lost', hasOutput: false })
  const failed = past(
    { id: 'failed', taskRevision: 2, hasOutput: false },
    { endedMs: NOW, outcome: 'failed', exitCode: null, error: 'LAUNCH_FAILED' },
  )
  const desk = withTasks(task({ revision: 2, history: [failed, before, lost] }))
  desk.on('watch_run', ({ runId }) => ({
    run: run({ id: runId, phase: 'ended', end: before.end }),
    log: log({ lines: lines(1, 1), last: 1 }),
    version: 1,
  }))
  const user = await open(desk)
  const sheet = within(await screen.findByRole('region', { name: '启动演示' }))
  expect(sheet.getByText('系统没有启动这个程序', { selector: 'p > span' })).toBeVisible()
  expect(sheet.getByText('这一次没有输出。更早一次的输出在下面的运行记录里。')).toBeVisible()
  expect(sheet.queryByRole('log')).toBeNull()
  expect(desk.got('watch_run')).toEqual([])
  // 没有运行过，也就没有用时。
  expect(sheet.queryByText(/^用时/, { selector: 'p > span' })).toBeNull()

  await user.click(sheet.getByText('最近 3 次运行'))
  // 只有还保留着输出的那一次可以看。
  await user.click(sheet.getByRole('button', { name: '查看输出' }))
  expect(await sheet.findByText('第 1 行')).toBeVisible()
  expect(desk.got('watch_run')).toEqual([{ space: 'local', runId: 'before', after: 0, seen: 0 }])
  await user.click(sheet.getByRole('button', { name: '收起输出' }))
  expect(sheet.queryByRole('log')).toBeNull()
})

test('正常结束却没有写出任何内容，和还没有输出不是一回事', async () => {
  const desk = withTasks(task({ run: run() }))
  const next = feed(desk)
  await open(desk)
  expect(await screen.findByText('还没有输出')).toBeVisible()
  const summary = past()
  const last = run({ phase: 'ended', end: summary.end })
  await next(last, log())
  await running(desk, last, { history: [summary] })
  expect(await screen.findByText('没有输出')).toBeVisible()
})

test('不能识别的旧任务照样列出，重新填写之前不能运行', async () => {
  const reason = '保存的内容缺少程序。'
  const broken = task({
    id: 'draft',
    name: '早期草案',
    spec: null,
    broken: { reason, stored: '{"command":"make run"}' },
    command: '',
    history: [past()],
  })
  const desk = withTasks(broken, task())
  desk.on('save_task', ({ draft }) => {
    desk.board.tasks = [task({ id: 'draft', name: draft.name, spec: draft.spec, revision: 2 })]
    void desk.tell({ kind: 'tasks', projectId: 'harbor' })
    return 'draft'
  })
  const user = await open(desk)
  const entry = await screen.findByRole('button', { name: /^早期草案/ })
  expect(entry).toHaveTextContent('需要修复')
  expect(screen.getByRole('button', { name: /^启动演示/ })).toHaveTextContent('还没有运行过')
  const sheet = within(screen.getByRole('region', { name: '早期草案' }))
  expect(sheet.getByRole('alert')).toHaveTextContent(
    '保存的内容缺少程序。重新填写并保存之后才能运行，在那之前原来的内容会一直保留。',
  )
  expect(sheet.queryByRole('button', { name: /^(启动|运行)…$/ })).toBeNull()
  expect(sheet.queryByRole('button', { name: '复制任务' })).toBeNull()
  expect(sheet.getByText('最近 1 次运行')).toBeVisible()
  await user.click(sheet.getByText('原来保存的内容'))
  expect(sheet.getByText('{"command":"make run"}')).toBeVisible()

  await user.click(sheet.getByRole('button', { name: '重新填写…' }))
  const dialog = within(screen.getByRole('dialog', { name: '编辑任务' }))
  // 填写时可以照着原文，名称不用重写。
  expect(dialog.getByText('{"command":"make run"}')).toBeVisible()
  expect(dialog.getByLabelText('名称')).toHaveValue('早期草案')
  expect(dialog.getByRole('button', { name: '保存' })).toBeDisabled()
  await user.type(dialog.getByLabelText('程序位置'), 'bin/run.exe')
  await user.click(dialog.getByRole('button', { name: '保存' }))
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
  expect(desk.got('save_task')[0].draft).toMatchObject({
    seen: { id: 'draft', revision: 1 },
    name: '早期草案',
    spec: { program: { origin: 'worktree', path: 'bin/run.exe' } },
  })
  expect(await sheet.findByRole('button', { name: /^(启动|运行)…$/ })).toBeEnabled()
  expect(sheet.queryByRole('alert')).toBeNull()
})

test('不能识别的旧任务可以直接删除', async () => {
  const desk = withTasks(
    task({ name: '早期草案', spec: null, broken: { reason: '没有内容。', stored: '{}' } }),
  )
  desk.on('delete_task', () => {
    desk.board.tasks = []
    void desk.tell({ kind: 'tasks', projectId: 'harbor' })
  })
  const user = await open(desk)
  await user.click(await screen.findByRole('button', { name: '删除任务' }))
  await user.click(screen.getByRole('button', { name: '删除' }))
  expect(await screen.findByText(/^还没有任务。/)).toBeVisible()
  expect(desk.got('delete_task')).toEqual([{ space: 'local', taskId: 'demo' }])
})

test('保存、启动、删除的途中关掉对话框，迟到的结果不再改变选择', async () => {
  const desk = withTasks(task(), task({ id: 'other', name: '别的任务' }))
  const saving = Promise.withResolvers<string>()
  const starting = Promise.withResolvers<RunView>()
  const removing = Promise.withResolvers<void>()
  desk
    .on('save_task', () => saving.promise)
    .on('prepare_run', () => preview())
    .on('start_run', () => starting.promise)
    .on('delete_task', () => removing.promise)
  const user = await open(desk)
  const cancel = () => user.click(screen.getByRole('button', { name: '取消' }))
  const first = () => user.click(screen.getByRole('button', { name: /^启动演示/ }))
  const second = async () => {
    await user.click(screen.getByRole('button', { name: /^别的任务/ }))
    await user.click(screen.getByRole('button', { name: '编辑任务' }))
  }
  /** 正在编辑的还是另一个任务。 */
  const undisturbed = () => {
    expect(screen.getByRole('region', { name: '别的任务' })).toBeVisible()
    const dialog = screen.getByRole('dialog', { name: '编辑任务' })
    expect(within(dialog).getByLabelText('名称')).toHaveValue('别的任务')
  }
  await screen.findByRole('region', { name: '启动演示' })

  await user.click(screen.getByRole('button', { name: '编辑任务' }))
  await user.click(screen.getByRole('button', { name: '保存' }))
  await cancel()
  await second()
  await act(async () => saving.resolve('demo'))
  expect(await screen.findByText('已保存任务 启动演示')).toBeVisible()
  undisturbed()

  await cancel()
  await first()
  await user.click(screen.getByRole('button', { name: '启动…' }))
  await waitFor(() => expect(screen.getByRole('button', { name: '启动' })).toBeEnabled())
  await user.click(screen.getByRole('button', { name: '启动' }))
  await cancel()
  await second()
  await act(async () => starting.resolve(run()))
  expect(await screen.findByText('启动演示 已启动')).toBeVisible()
  undisturbed()

  await cancel()
  await first()
  await user.click(screen.getByRole('button', { name: '删除任务' }))
  await user.click(screen.getByRole('button', { name: '删除' }))
  await cancel()
  await second()
  await act(async () => removing.resolve())
  expect(await screen.findByText('已删除任务 启动演示')).toBeVisible()
  undisturbed()
})

test('切换项目后，从侧栏或首页回到仍在运行的任务', async () => {
  const desk = withTasks(task({ run: run() }))
  desk.overview = overview({ projects: [card(), card({ id: 'other', name: '别处' })] })
  const user = desk.open()
  const rail = await screen.findByRole('navigation', { name: '项目与书签' })
  expect(await screen.findByRole('heading', { name: '正在运行' })).toBeVisible()
  await user.click(await within(rail).findByRole('button', { name: /^启动演示 · 8080/ }))
  expect(await screen.findByRole('region', { name: '启动演示' })).toBeVisible()
  expect(desk.got('open_project')[0]).toMatchObject({ projectId: 'harbor' })
})

test('建议要核对后才会保存，复制的任务绑定正在查看的工作树', async () => {
  const hotfix = tree({ id: 'hotfix', path: 'D:\\work\\Harbor-hotfix', main: false })
  const desk = withTasks(task({ worktreeId: 'hotfix', directory: hotfix.path }))
  desk.view = project({ worktrees: [tree(), hotfix] })
  const spec = {
    v: 1,
    kind: 'once' as const,
    program: { origin: 'tool' as const, name: 'go' },
    cwd: '.',
    args: ['test', './...'],
  }
  desk.board.suggestions = [
    { name: '运行测试', evidence: 'go.mod', command: 'go test ./...', spec },
  ]
  desk.on('save_task', () => 'new')
  const user = await open(desk)
  await user.click(await screen.findByRole('button', { name: '核对并添加' }))
  expect(desk.got('save_task')).toEqual([])
  const dialog = screen.getByRole('dialog', { name: '新建任务' })
  expect(within(dialog).getByLabelText('工具名称')).toHaveValue('go')
  expect(within(dialog).getByLabelText(/^参数/)).toHaveValue('test\n./...')
  await user.click(within(dialog).getByRole('button', { name: '保存' }))
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
  const draft = { seen: null, projectId: 'harbor', worktreeId: 'main-tree', name: '运行测试', spec }
  expect(desk.got('save_task')).toEqual([{ space: 'local', draft }])

  await user.click(screen.getByRole('button', { name: '复制任务' }))
  expect(screen.getByLabelText('在哪个工作树运行')).toHaveDisplayValue('D:\\work\\Harbor')
})

test('任务绑定的目录在工作区之外时写明，可以改到别的工作树', async () => {
  const away = { id: 'away', path: 'E:\\side\\Harbor-hotfix' }
  const desk = withTasks(task({ worktreeId: 'away', directory: away.path }))
  desk.view = project({ outside: [away.path], retained: [away] })
  desk.on('save_task', () => 'demo')
  const user = await open(desk)
  const group = await screen.findByRole('heading', { name: /^在 .*Harbor-hotfix\s*在工作区之外$/ })
  expect(group).toBeVisible()
  await user.click(screen.getByRole('button', { name: '编辑任务' }))
  const place = screen.getByLabelText(/^在哪个工作树运行/)
  expect(place).toHaveDisplayValue(`${away.path}（在工作区之外）`)
  expect(screen.getByText(/请先把这个目录添加为工作区/)).toBeVisible()
  await user.selectOptions(place, 'main-tree')
  expect(screen.queryByText(/请先把这个目录添加为工作区/)).toBeNull()
  await user.click(screen.getByRole('button', { name: '保存' }))
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
  expect(desk.got('save_task')[0].draft).toMatchObject({ worktreeId: 'main-tree' })
})

test('修改时带上看到的版本，别处先改过就不覆盖', async () => {
  const desk = withTasks(task({ revision: 3 }))
  desk.on('save_task', () => {
    throw failure('STALE', '任务已经在别处改过，请重新打开。')
  })
  const user = await open(desk)
  await user.click(await screen.findByRole('button', { name: '编辑任务' }))
  await user.clear(screen.getByLabelText(/^端口/))
  await user.type(screen.getByLabelText(/^端口/), '八千')
  await user.click(screen.getByRole('button', { name: '保存' }))
  expect(await screen.findByRole('alert')).toHaveTextContent('端口需要是 1 到 65535 之间的整数。')
  expect(desk.got('save_task')).toEqual([])

  await user.clear(screen.getByLabelText(/^端口/))
  await user.type(screen.getByLabelText(/^端口/), '9000')
  await user.click(screen.getByRole('button', { name: '保存' }))
  await waitFor(() => expect(screen.getByRole('alert')).toHaveTextContent('已经在别处改过'))
  expect(desk.got('save_task')[0].draft).toMatchObject({
    seen: { id: 'demo', revision: 3 },
    spec: { port: 9000 },
  })
})

test('关闭窗口时列出仍在运行的任务，由用户决定', async () => {
  const desk = withTasks(task({ run: run() }))
  const user = desk.open()
  await screen.findByRole('navigation', { name: '项目与书签' })
  const ask = async () => {
    await act(async () => desk.askExit?.onmessage([run()]))
    return screen.getByRole('dialog', { name: '还有任务在运行' })
  }
  expect(within(await ask()).getByText('启动演示')).toBeVisible()
  expect(desk.got('exit_shown')).toHaveLength(1)
  await user.click(screen.getByRole('button', { name: '取消' }))
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
  expect(desk.got('quit')).toEqual([])

  await ask()
  await user.click(screen.getByRole('button', { name: '留在后台运行' }))
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
  expect(desk.got('run_in_background')).toHaveLength(1)

  await ask()
  desk.on('quit', () => new Promise(() => {}))
  await user.click(screen.getByRole('button', { name: '停止并退出' }))
  expect(await screen.findByRole('button', { name: '正在停止…' })).toBeDisabled()
  expect(desk.got('quit')).toHaveLength(1)
})
