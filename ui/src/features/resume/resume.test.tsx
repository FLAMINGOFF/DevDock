import { act, screen, waitFor, within } from '@testing-library/react'
import type { UserEvent } from '@testing-library/user-event'
import { expect, onTestFinished, test, vi } from 'vitest'
import type {
  BookmarkDraft,
  MaterialCheck,
  ResumePlan,
  TaskView,
  VersionCheck,
} from '../../bridge/types'
import { Desk, failure } from '../../test/desk'
import {
  bookmark,
  card,
  commit,
  detail,
  material,
  NOW,
  oid,
  overview,
  project,
  task,
  tree,
} from '../../test/fixtures'

const report = material({ id: 'report', title: '审查报告' })
const notes = material({ id: 'notes', title: '会议记录', state: 'confirmed' })

function plan(change: Partial<ResumePlan> = {}): ResumePlan {
  const directory = 'D:\\work\\Harbor'
  return {
    bookmark: bookmark(),
    project: 'Harbor',
    directory: { saved: directory, current: directory, presence: 'present', outside: false },
    version: { kind: 'same', commit: commit('b', '修复重连') },
    material: null,
    task: null,
    ...change,
  }
}

async function resume(desk: Desk, value: ResumePlan) {
  desk.overview = overview({ projects: [card()], bookmarks: [value.bookmark] })
  desk.on('preview_resume', () => value)
  const user = desk.open()
  await user.click(await screen.findByRole('button', { name: '继续' }))
  await screen.findByRole('heading', { name: value.bookmark.note, level: 1 })
  return user
}

/** 打开项目。没有点选任何资料或任务。 */
async function open(desk: Desk) {
  desk.on('save_bookmark', ({ draft }) => bookmark({ ...draft, id: draft.id ?? 'new' }))
  const user = desk.open()
  const rail = await screen.findByRole('navigation', { name: '项目与书签' })
  await user.click(within(rail).getByRole('button', { name: 'Harbor' }))
  await screen.findByRole('heading', { name: 'Harbor', level: 1 })
  return user
}

async function start(user: UserEvent) {
  await user.click(screen.getByRole('button', { name: '保存位置' }))
  return within(screen.getByRole('dialog', { name: '保存位置' }))
}

/** 直接按下「保存」，返回核心收到的内容。 */
async function save(desk: Desk, user: UserEvent): Promise<BookmarkDraft> {
  const dialog = screen.getByRole('dialog', { name: '保存位置' })
  await waitFor(() => expect(within(dialog).getByRole('button', { name: '保存' })).toBeEnabled())
  await user.click(within(dialog).getByRole('button', { name: '保存' }))
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
  return desk.got('save_bookmark').at(-1).draft
}

/** 某一项核对的状态。 */
function state(title: string): HTMLElement {
  const item = screen.getByRole('heading', { name: title }).closest('li')
  if (!item) throw new Error(`没有「${title}」这一项`)
  return item
}

test('保存位置时带上正在看的资料和文件，再次保存默认更新同一个书签', async () => {
  const desk = new Desk({ view: project({ materials: [report] }) })
  desk.on('save_bookmark', ({ draft }) => {
    const saved = bookmark({ note: draft.note, materialId: draft.materialId })
    desk.overview = overview({ projects: [card()], bookmarks: [saved] })
    void desk.tell({ kind: 'catalog' })
    return saved
  })
  const user = desk.open()
  const rail = await screen.findByRole('navigation', { name: '项目与书签' })
  await user.click(within(rail).getByRole('button', { name: 'Harbor' }))
  await user.click(await screen.findByRole('button', { name: /^审查报告/ }))
  await user.click(screen.getByRole('button', { name: '保存位置' }))
  await user.type(screen.getByLabelText('下一步'), '核对重启')
  await user.click(within(screen.getByRole('dialog')).getByRole('button', { name: '保存' }))
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
  expect(desk.got('save_bookmark')).toEqual([
    {
      space: 'local',
      draft: {
        id: null,
        projectId: 'harbor',
        worktreeId: 'main-tree',
        materialId: 'report',
        file: null,
        taskId: null,
        note: '核对重启',
      },
    },
  ])

  await user.click(screen.getByRole('button', { name: '保存位置' }))
  expect(screen.getByLabelText('下一步')).toHaveValue('核对重启')
  expect(screen.getByRole('option', { name: '更新「核对重启」', selected: true })).toBeVisible()
})

test('没有点选过时保存的是列表里显示的那一份，换了筛选也一样', async () => {
  const desk = new Desk({ view: project({ materials: [report, notes] }) })
  const user = await open(desk)
  const shown = () => within(screen.getByRole('article')).getByRole('heading').textContent
  expect(shown()).toBe('审查报告')
  expect((await start(user)).getByLabelText('同时记住资料「审查报告」')).toBeChecked()
  expect(await save(desk, user)).toMatchObject({ materialId: 'report', file: null, taskId: null })

  desk.view = project({ materials: [{ ...report, state: 'ignored' }, notes] })
  await desk.tell({ kind: 'project', projectId: 'harbor' })
  await waitFor(() => expect(shown()).toBe('会议记录'))
  await start(user)
  expect(await save(desk, user)).toMatchObject({ materialId: 'notes' })

  await user.click(screen.getByRole('button', { name: '已忽略 1' }))
  expect(shown()).toBe('审查报告')
  // 离开标签页再回来，筛选和显示的资料都还在。
  await user.click(screen.getByRole('button', { name: /^本地改动/ }))
  expect((await start(user)).queryByLabelText(/同时记住资料/)).toBeNull()
  expect(await save(desk, user)).toMatchObject({ materialId: null })
  await user.click(screen.getByRole('button', { name: /^关联资料/ }))
  expect(shown()).toBe('审查报告')
  const dialog = await start(user)
  // 打开之后列表变了，要保存的还是刚才看到的那一份。
  desk.view = project({ materials: [{ ...notes, state: 'ignored' }, report] })
  await desk.tell({ kind: 'project', projectId: 'harbor' })
  await waitFor(() => expect(shown()).toBe('会议记录'))
  await user.click(dialog.getByLabelText('同时记住资料「审查报告」'))
  expect(await save(desk, user)).toMatchObject({ materialId: null })
  await start(user)
  expect(await save(desk, user)).toMatchObject({ materialId: 'notes' })
})

test('没有点选过任务时保存正在查看的目录里的那一个，也可以不带', async () => {
  const hotfix = tree({ id: 'hotfix', path: 'D:\\work\\Harbor-hotfix', main: false, branch: 'fix' })
  const desk = new Desk({ view: project({ worktrees: [tree(), hotfix] }) })
  desk.board.tasks = [
    task({ id: 'there', name: '热修服务', worktreeId: 'hotfix', directory: hotfix.path }),
    // 许可读取 Git 之前创建的任务没有指定工作树，它和主工作树是同一个目录。
    task({ id: 'here', name: '主线服务', worktreeId: null }),
  ]
  const user = await open(desk)
  await user.click(screen.getByRole('button', { name: '任务与服务' }))
  await screen.findByRole('button', { name: /^主线服务/, pressed: true })
  expect((await start(user)).getByLabelText('同时记住任务「主线服务」')).toBeChecked()
  expect(await save(desk, user)).toMatchObject({ worktreeId: 'main-tree', taskId: 'here' })

  const dialog = await start(user)
  await user.click(dialog.getByLabelText('同时记住任务「主线服务」'))
  expect(await save(desk, user)).toMatchObject({ taskId: null })

  // 任务在别的目录里运行时不能一起保存，要说明原因。
  await user.click(screen.getByRole('button', { name: /^热修服务/ }))
  expect((await start(user)).getByText(/「热修服务」在另一个目录/)).toBeVisible()
  expect(await save(desk, user)).toMatchObject({ worktreeId: 'main-tree', taskId: null })
  await user.click(screen.getByRole('button', { name: /^fix/ }))
  await start(user)
  expect(await save(desk, user)).toMatchObject({ worktreeId: 'hotfix', taskId: 'there' })
})

test('还没有许可读取 Git 时，保存的也是显示着的任务', async () => {
  const asking = card({ gitAccess: 'denied' })
  // 收回许可之后，以前读到的工作树还留在记录里，但页面不再显示。
  const desk = new Desk({ view: project({ project: asking, materials: [report] }) })
  desk.board.tasks = [task({ worktreeId: null })]
  const user = await open(desk)
  await screen.findByRole('button', { name: /^启动演示/, pressed: true })
  await start(user)
  expect(await save(desk, user)).toMatchObject({
    worktreeId: null,
    materialId: null,
    taskId: 'demo',
  })
})

test('任务还没有读出来时先不能保存，读不出来就说明这次不带任务', async () => {
  const desk = new Desk()
  const board = Promise.withResolvers<{ tasks: TaskView[]; suggestions: []; scripts: [] }>()
  desk.on('task_board', () => board.promise)
  const user = await open(desk)
  await user.click(screen.getByRole('button', { name: '任务与服务' }))
  const dialog = await start(user)
  expect(dialog.getByText('正在读取任务…')).toBeVisible()
  expect(dialog.getByRole('button', { name: '保存' })).toBeDisabled()
  desk.on('task_board', () => {
    throw failure('STORE_FAILED', '数据库正忙。')
  })
  await act(async () => board.reject(failure('STORE_FAILED', '数据库正忙。')))
  expect(await dialog.findByText(/现在保存就不会带上任务。数据库正忙。/)).toBeVisible()
  expect(dialog.getByRole('button', { name: '保存' })).toBeEnabled()

  desk.on('task_board', () => ({ tasks: [task()], suggestions: [], scripts: [] }))
  await user.click(dialog.getByRole('button', { name: '重试' }))
  expect(await dialog.findByLabelText('同时记住任务「启动演示」')).toBeChecked()
  expect(await save(desk, user)).toMatchObject({ taskId: 'demo' })
})

test('重新打开之后从书签恢复，直接再保存不会丢掉资料、文件和任务', async () => {
  const saved = bookmark({ materialId: 'notes', material: 'x', file: '报告.md', taskId: 'demo' })
  const desk = new Desk({ view: project({ materials: [report, notes] }) })
  desk.board.tasks = [task({ id: 'other', name: '别的任务' }), task()]
  const file = { name: '报告.md', kind: 'file', size: 6, modifiedMs: NOW, text: true } as const
  desk.on('get_material', () => detail(notes, { entries: [file] }))
  desk.on('preview_file', () => ({ text: '结论', size: 6, truncated: false, encoding: 'UTF-8' }))
  desk.on('save_bookmark', ({ draft }) => bookmark({ ...draft }))
  const checked = { id: 'demo', name: '启动演示', savedRevision: 1, currentRevision: 1 }
  const user = await resume(
    desk,
    plan({ bookmark: saved, material: intact, task: { ...checked, moved: false } }),
  )
  await user.click(screen.getByRole('button', { name: '回到这个位置' }))
  expect(await screen.findByText('结论')).toBeVisible()
  const dialog = await start(user)
  expect(dialog.getByLabelText('同时记住资料「会议记录」中的 报告.md')).toBeChecked()
  expect(await dialog.findByLabelText('同时记住任务「启动演示」')).toBeChecked()
  expect(await save(desk, user)).toMatchObject({
    id: saved.id,
    materialId: 'notes',
    file: '报告.md',
    taskId: 'demo',
  })
})

test('系统时间往回调之后，再打开书签仍然重新核对', async () => {
  const other = bookmark({ id: 'other', note: '另一件事' })
  const desk = new Desk()
  const user = await resume(desk, plan())
  desk.overview = overview({ projects: [card()], bookmarks: [bookmark(), other] })
  await desk.tell({ kind: 'catalog' })
  const checked = () => desk.got('preview_resume').length
  const rail = within(screen.getByRole('navigation', { name: '项目与书签' }))
  const show = async (note: string, version: VersionCheck) => {
    desk.on('preview_resume', ({ bookmarkId }) =>
      plan({ bookmark: bookmarkId === 'other' ? other : bookmark(), version }),
    )
    const before = checked()
    await user.click(await rail.findByRole('button', { name: new RegExp(`^${note}`) }))
    await screen.findByRole('heading', { name: note, level: 1 })
    await waitFor(() => expect(checked()).toBe(before + 1))
  }
  const same: VersionCheck = { kind: 'same', commit: commit('b', '修复重连') }
  await show('另一件事', same)
  await user.click(screen.getByRole('button', { name: '回到这个位置' }))
  await screen.findByRole('heading', { name: 'Harbor', level: 1 })

  const now = Date.now()
  const clock = vi.spyOn(Date, 'now').mockImplementation(() => now - 60 * 60 * 1000)
  onTestFinished(() => clock.mockRestore())
  // 从别的页面回来，以及直接换到另一个书签。
  for (const note of ['另一件事', '核对重启']) {
    await show(note, { kind: 'lost', oid: oid('b'), current: null })
    await waitFor(() => expect(state('代码版本')).toHaveTextContent('找不到原来的提交'))
  }
})

/** 一个带着资料、文件和任务的书签，和不同于它的页面默认项。 */
function located() {
  const mark = bookmark({
    id: 'mark',
    materialId: 'notes',
    material: 'Harbor-notes',
    file: '报告.md',
    taskId: 'demo',
    task: '启动演示',
    note: '核对结论',
    seen: 'first',
  })
  const desk = new Desk({
    view: project({ materials: [report, notes] }),
    overview: overview({ projects: [card()], bookmarks: [mark] }),
  })
  desk.board.tasks = [task({ id: 'other', name: '别的任务' }), task()]
  return { desk, mark }
}

const kept = { id: 'mark', materialId: 'notes', file: '报告.md', taskId: 'demo' }

/** 在打开的窗口里选择更新已有的书签。 */
async function update(user: UserEvent, title: string) {
  const dialog = await start(user)
  await user.selectOptions(dialog.getByLabelText('保存为'), `更新「${title}」`)
  return dialog
}

test.each(['关联资料', '版本对比', '本地改动', '任务与服务'])(
  '重新启动之后在「%s」里更新书签，只改备注，原有的资料、文件和任务都还在',
  async tab => {
    const { desk } = located()
    desk.on('compare_revisions', () => new Promise(() => {}))
    const user = await open(desk)
    await user.click(screen.getByRole('button', { name: new RegExp(`^${tab}`) }))
    const dialog = await update(user, '核对结论')
    const note = dialog.getByLabelText('下一步')
    expect(note).toHaveValue('核对结论')
    expect(dialog.getByLabelText(/^同时记住资料「会议记录」中的 报告.md/)).toBeChecked()
    expect(await dialog.findByLabelText(/^同时记住任务「启动演示」/)).toBeChecked()
    await user.type(note, '，再问一次')
    expect(await save(desk, user)).toMatchObject({ ...kept, note: '核对结论，再问一次' })
    expect(desk.got('save_bookmark')[0].seen).toBe('first')
  },
)

test('用户自己取消勾选，才会从书签里去掉', async () => {
  const { desk } = located()
  const user = await open(desk)
  await user.click(screen.getByRole('button', { name: /^本地改动/ }))
  const dialog = await update(user, '核对结论')
  await user.click(dialog.getByLabelText('同时记住资料「会议记录」中的 报告.md'))
  expect(await save(desk, user)).toMatchObject({ ...kept, materialId: null, file: null })

  await user.click((await update(user, '核对结论')).getByLabelText('同时记住任务「启动演示」'))
  expect(await save(desk, user)).toMatchObject({ ...kept, taskId: null })
})

test('页面上的和书签原有的不同时，点选过的优先，也可以改回原来的或都不带', async () => {
  const { desk } = located()
  const user = await open(desk)
  await user.click(await screen.findByRole('button', { name: /^审查报告/ }))
  let dialog = await update(user, '核对结论')
  expect(dialog.getByLabelText('同时记住资料「审查报告」')).toBeChecked()
  expect(await save(desk, user)).toMatchObject({ ...kept, materialId: 'report', file: null })

  dialog = await update(user, '核对结论')
  await user.click(dialog.getByLabelText('同时记住资料「会议记录」中的 报告.md（书签里原来的）'))
  expect(await save(desk, user)).toMatchObject(kept)
  dialog = await update(user, '核对结论')
  await user.click(dialog.getByLabelText('不带资料'))
  expect(await save(desk, user)).toMatchObject({ ...kept, materialId: null, file: null })

  await user.click(screen.getByRole('button', { name: '任务与服务' }))
  await user.click(await screen.findByRole('button', { name: /^别的任务/ }))
  dialog = await update(user, '核对结论')
  expect(dialog.getByLabelText('同时记住任务「别的任务」')).toBeChecked()
  // 不在资料页时，之前点选过的资料只供选择。
  expect(dialog.getByLabelText('同时记住资料「审查报告」')).not.toBeChecked()
  expect(await save(desk, user)).toMatchObject({ ...kept, taskId: 'other' })
})

test('换一个要更新的书签，内容跟着换，已经写下的备注不动', async () => {
  const { desk, mark } = located()
  const plain = bookmark({ id: 'plain', note: '另一件事' })
  desk.overview = overview({ projects: [card()], bookmarks: [mark, plain] })
  const user = await open(desk)
  await user.click(screen.getByRole('button', { name: /^本地改动/ }))
  const dialog = await update(user, '核对结论')
  await user.click(dialog.getByLabelText('同时记住任务「启动演示」'))
  await user.selectOptions(dialog.getByLabelText('保存为'), '更新「另一件事」')
  const note = dialog.getByLabelText('下一步')
  expect(note).toHaveValue('另一件事')
  expect(dialog.queryByLabelText(/^同时记住/)).toBeNull()
  await user.selectOptions(dialog.getByLabelText('保存为'), '新的书签')
  expect(note).toHaveValue('')
  await user.type(note, '改过的')
  await user.selectOptions(dialog.getByLabelText('保存为'), '更新「核对结论」')
  expect(note).toHaveValue('改过的')
  // 之前是在另一次选择里取消的，不算数。
  expect(dialog.getByLabelText('同时记住任务「启动演示」')).toBeChecked()
  expect(await save(desk, user)).toMatchObject({ ...kept, note: '改过的' })
})

const hotfix = tree({
  id: 'hotfix',
  path: 'D:\\work\\Harbor-hotfix',
  main: false,
  branch: 'fix',
  head: oid('a'),
})

test('点选了另一个工作树再更新，书签改到那里，绑定在原来目录的任务不能再带着', async () => {
  const { desk, mark } = located()
  desk.view = project({ materials: [report, notes], worktrees: [tree(), hotfix] })
  const user = await open(desk)
  await user.click(screen.getByRole('button', { name: /^fix/ }))
  await user.click(screen.getByRole('button', { name: /^本地改动/ }))
  let dialog = await update(user, '核对结论')
  expect(dialog.getByLabelText(hotfix.path)).toBeChecked()
  expect(dialog.getByLabelText(`${mark.directory}（书签里原来的）`)).not.toBeChecked()
  expect(await dialog.findByText(/「启动演示」在另一个目录/)).toHaveTextContent(
    '更新之后，书签不再带着它。',
  )
  expect(await save(desk, user)).toMatchObject({ ...kept, worktreeId: 'hotfix', taskId: null })

  // 目录没有换，只是任务后来改绑到了别处，书签仍然记着它。
  desk.board.tasks = [task({ worktreeId: 'hotfix', directory: hotfix.path })]
  await user.click(screen.getByRole('button', { name: /^main/ }))
  await desk.tell({ kind: 'tasks', projectId: 'harbor' })
  dialog = await update(user, '核对结论')
  expect(dialog.queryByText(/在另一个目录/)).toBeNull()
  expect(await save(desk, user)).toMatchObject({ ...kept, worktreeId: 'main-tree' })
})

test('没有点选过工作树时，更新书签保留它原来的目录和版本，也可以改到页面上的', async () => {
  const { desk, mark } = located()
  desk.view = project({ materials: [report, notes], worktrees: [tree(), hotfix] })
  const elsewhere = { ...mark, worktreeId: 'hotfix', directory: hotfix.path }
  desk.overview = overview({ projects: [card()], bookmarks: [elsewhere] })
  const there = task({ worktreeId: 'hotfix', directory: hotfix.path })
  desk.board.tasks = [task({ id: 'other', name: '别的任务' }), there]
  // 从侧栏打开项目，先显示的是主工作树。
  const user = await open(desk)
  expect(screen.getByRole('button', { name: /^main/, pressed: true })).toBeVisible()
  await user.click(screen.getByRole('button', { name: /^本地改动/ }))
  let dialog = await start(user)
  expect(dialog.getByText('D:\\work\\Harbor')).toBeVisible()
  expect(dialog.queryByRole('radio')).toBeNull()
  await user.click(dialog.getByRole('button', { name: '取消' }))

  dialog = await update(user, '核对结论')
  expect(dialog.getByLabelText(`${hotfix.path}（书签里原来的）`)).toBeChecked()
  expect(dialog.getByText('aaaaaaa')).toBeVisible()
  expect(await dialog.findByLabelText('同时记住任务「启动演示」')).toBeChecked()
  await user.type(dialog.getByLabelText('下一步'), '！')
  expect(await save(desk, user)).toMatchObject({ ...kept, worktreeId: 'hotfix' })

  dialog = await update(user, '核对结论')
  await user.click(dialog.getByLabelText('D:\\work\\Harbor'))
  expect(dialog.getByText('bbbbbbb')).toBeVisible()
  expect(await dialog.findByText(/「启动演示」在另一个目录/)).toHaveTextContent(hotfix.path)
  expect(await save(desk, user)).toMatchObject({ ...kept, worktreeId: 'main-tree', taskId: null })
})

test('书签的目录在工作区之外时提示重新添加，只改备注不会换掉它', async () => {
  const away = { id: 'away', path: 'E:\\side\\Harbor-hotfix' }
  const mark = bookmark({
    worktreeId: 'away',
    directory: away.path,
    taskId: 'demo',
    task: '启动演示',
    head: oid('a'),
  })
  const desk = new Desk({ view: project({ outside: [away.path], retained: [away] }) })
  desk.board.tasks = [task({ worktreeId: 'away', directory: away.path })]
  desk.on('save_bookmark', ({ draft }) => bookmark(draft))
  desk.on('pick_root', () => null)
  const reason = failure('OUT_OF_SCOPE', '该位置不在已添加的工作区内。')
  const checked = { id: 'demo', name: '启动演示', savedRevision: 1, currentRevision: 1 }
  const user = await resume(
    desk,
    plan({
      bookmark: mark,
      directory: { saved: away.path, current: away.path, presence: 'unknown', outside: true },
      version: { kind: 'unknown', oid: oid('a'), reason },
      task: { ...checked, moved: false },
    }),
  )
  expect(state('工作目录')).toHaveTextContent('在工作区之外')
  expect(screen.getByRole('button', { name: '用编辑器打开目录' })).toBeDisabled()
  await user.click(within(state('工作目录')).getByRole('button', { name: '添加工作区' }))
  expect(desk.got('pick_root')).toHaveLength(1)

  // 项目页只提到它一次，显示的是主工作树。
  await user.click(screen.getByRole('button', { name: '查看项目' }))
  expect(await screen.findByText(/不在任何工作区里/)).toHaveTextContent(away.path)
  const trees = within(screen.getByRole('region', { name: '工作树' }))
  expect(trees.getAllByText(away.path)).toHaveLength(1)
  expect(trees.getByText('另有 1 个工作树在工作区之外，只显示位置')).toBeVisible()
  expect(trees.getByText(/绑定在那里的书签和任务都还保留着/)).toBeInTheDocument()
  expect(trees.getByRole('button', { name: /^main/ })).toHaveAttribute('aria-pressed', 'true')
  const group = await screen.findByRole('heading', { name: /^在 .*Harbor-hotfix\s*在工作区之外$/ })
  expect(group).toBeVisible()

  let dialog = await start(user)
  const original = `${away.path}（书签里原来的）`
  expect(dialog.getByLabelText(original)).toBeChecked()
  expect(dialog.getByText('aaaaaaa')).toBeVisible()
  expect(dialog.getByText(/^现在打不开这个目录/)).toHaveTextContent('仍然保留书签原来的目录')
  await user.type(dialog.getByLabelText('下一步'), '！')
  const same = { id: mark.id, worktreeId: 'away', taskId: 'demo' }
  expect(await save(desk, user)).toMatchObject({ ...same, note: `${mark.note}！` })

  // 自己点选了别的工作树，才改成它。
  await user.click(screen.getByRole('button', { name: /^main/ }))
  expect(screen.queryByText(/不在任何工作区里/)).toBeNull()
  dialog = await start(user)
  expect(dialog.queryByText(/^现在打不开这个目录/)).toBeNull()
  expect(dialog.getByLabelText(original)).not.toBeChecked()
  expect(await save(desk, user)).toMatchObject({ worktreeId: 'main-tree', taskId: null })
})

test('收回读取仓库的许可之后，只改备注也不会换掉书签的目录', async () => {
  const mark = bookmark({ worktreeId: 'hotfix', directory: hotfix.path, head: oid('a') })
  const locked = card({ gitAccess: 'denied' })
  const desk = new Desk({ view: project({ project: locked, worktrees: [tree(), hotfix] }) })
  desk.on('save_bookmark', ({ draft }) => bookmark(draft))
  const user = await resume(desk, plan({ bookmark: mark }))
  await user.click(screen.getByRole('button', { name: '回到这个位置' }))
  await screen.findByRole('heading', { name: 'Harbor', level: 1 })
  const dialog = await start(user)
  expect(dialog.getByText(hotfix.path)).toBeVisible()
  expect(dialog.getByText('aaaaaaa')).toBeVisible()
  expect(await save(desk, user)).toMatchObject({ id: mark.id, worktreeId: 'hotfix' })
})

test('任务读不出来时，更新书签仍然保留它原来的任务', async () => {
  const { desk } = located()
  desk.on('task_board', () => {
    throw failure('STORE_FAILED', '数据库正忙。')
  })
  const user = await open(desk)
  await user.click(screen.getByRole('button', { name: '任务与服务' }))
  const dialog = await update(user, '核对结论')
  expect(
    await dialog.findByText(/现在保存只会保留书签里原来的「启动演示」。数据库正忙。/),
  ).toBeVisible()
  expect(await save(desk, user)).toMatchObject(kept)
})

test('书签刚刚变过时不覆盖，换上现在的内容再保存', async () => {
  const { desk, mark } = located()
  const user = await open(desk)
  await user.click(screen.getByRole('button', { name: /^本地改动/ }))
  // 界面还没有得知另一次保存，它把资料换成了审查报告。
  desk.on('save_bookmark', ({ draft, seen }) => {
    if (seen !== 'second') throw failure('STALE', '内容已经变化，请刷新后重试。')
    return bookmark(draft)
  })
  const dialog = await update(user, '核对结论')
  await user.type(dialog.getByLabelText('下一步'), '！')
  const latest = { ...mark, materialId: 'report', material: 'x', file: null, seen: 'second' }
  desk.overview = overview({ projects: [card()], bookmarks: [latest] })
  await user.click(dialog.getByRole('button', { name: '保存' }))
  expect(await dialog.findByRole('alert')).toHaveTextContent('刚刚有变化')
  expect(await dialog.findByLabelText('同时记住资料「审查报告」')).toBeChecked()
  expect(dialog.getByLabelText('下一步')).toHaveValue('核对结论！')
  expect(await save(desk, user)).toMatchObject({ id: 'mark', materialId: 'report', file: null })
})

test('正在重新读取书签时先不能更新', async () => {
  const { desk, mark } = located()
  const user = await open(desk)
  await user.click(screen.getByRole('button', { name: /^本地改动/ }))
  const dialog = await update(user, '核对结论')
  const button = dialog.getByRole('button', { name: '保存' })
  await waitFor(() => expect(button).toBeEnabled())
  const reading = Promise.withResolvers<unknown>()
  desk.on('overview', () => reading.promise)
  await desk.tell({ kind: 'catalog' })
  await waitFor(() => expect(button).toBeDisabled())
  const latest = { ...mark, note: '换过的', seen: 'second' }
  await act(async () => reading.resolve(overview({ projects: [card()], bookmarks: [latest] })))
  await waitFor(() => expect(dialog.getByLabelText('下一步')).toHaveValue('换过的'))
  await save(desk, user)
  expect(desk.got('save_bookmark')[0].seen).toBe('second')
})

test('保存途中去了别的项目，迟到的结果不影响那里', async () => {
  const other = card({ id: 'other', name: '别处' })
  const desk = new Desk({ overview: overview({ projects: [card(), other] }) })
  const late = Promise.withResolvers<unknown>()
  desk.on('get_project', ({ projectId }) =>
    project(projectId === 'other' ? { project: other } : { materials: [report] }),
  )
  const user = await open(desk)
  desk.on('save_bookmark', () => late.promise)
  const dialog = await start(user)
  await user.click(dialog.getByRole('button', { name: '保存' }))
  await user.click(dialog.getByRole('button', { name: '取消' }))
  const rail = screen.getByRole('navigation', { name: '项目与书签' })
  await user.click(within(rail).getByRole('button', { name: '别处' }))
  await screen.findByRole('heading', { name: '别处', level: 1 })
  await start(user)
  await act(async () => late.resolve(bookmark({ note: '迟到的' })))
  expect(await screen.findByText('已保存 · 迟到的')).toBeVisible()
  expect(screen.getByRole('dialog', { name: '保存位置' })).toBeVisible()
})

test('删除书签的途中去了别处，就留在那里', async () => {
  const desk = new Desk()
  const late = Promise.withResolvers<void>()
  desk.on('delete_bookmark', () => late.promise)
  const user = await resume(desk, plan())
  await user.click(screen.getByRole('button', { name: '删除书签' }))
  await user.click(screen.getByRole('button', { name: '设置' }))
  await act(async () => late.resolve())
  expect(await screen.findByText('已删除书签')).toBeVisible()
  expect(screen.getByRole('heading', { name: '设置' })).toBeVisible()
})

test('版本变过时可以直接看变了什么', async () => {
  const desk = new Desk()
  desk.on('compare_revisions', () => new Promise(() => {}))
  const user = await resume(
    desk,
    plan({
      version: {
        kind: 'changed',
        from: commit('a', '初始'),
        to: commit('b', '修复重连'),
        ahead: 2,
        behind: 0,
        files: 5,
      },
    }),
  )
  expect(state('代码版本')).toHaveTextContent('版本已变')
  expect(state('代码版本')).toHaveTextContent('比保存时多 2 个提交，5 个文件不同。')
  await user.click(screen.getByRole('button', { name: '看看变了什么' }))
  await waitFor(() =>
    expect(desk.got('compare_revisions')[0]).toMatchObject({
      from: { kind: 'commit', oid: oid('a') },
      to: { kind: 'worktree', worktreeId: 'main-tree' },
    }),
  )
})

test('打开书签只核对，不启动也不修改任何东西', async () => {
  const desk = new Desk({ view: project({ materials: [report] }) })
  const user = await resume(desk, plan())
  expect(state('工作目录')).toHaveTextContent('可以打开')
  expect(state('代码版本')).toHaveTextContent('没有变化')
  const reading = ['overview', 'subscribe', 'preview_resume', 'active_runs', 'watch_exit']
  expect(desk.calls.filter(call => !reading.includes(call.command))).toEqual([])
  await user.click(screen.getByRole('button', { name: '回到这个位置' }))
  expect(await screen.findByRole('heading', { name: 'Harbor', level: 1 })).toBeVisible()
  expect(desk.got('open_target')).toEqual([])
})

const versions: [string, VersionCheck, string, string][] = [
  ['没有记录', { kind: 'notRecorded' }, '没有版本', '保存时没有可以记录的提交。'],
  [
    '回到较早的提交',
    {
      kind: 'changed',
      from: commit('b', '修复重连'),
      to: commit('a', '初始'),
      ahead: 0,
      behind: 1,
      files: 0,
    },
    '版本已变',
    '比保存时少 1 个提交，文件内容相同。',
  ],
  [
    '历史被改写',
    {
      kind: 'changed',
      from: commit('b', '修复重连'),
      to: commit('c', '修复重连'),
      ahead: 1,
      behind: 3,
      files: 2,
    },
    '版本已变',
    '历史有分叉：现在独有 1 个提交，保存时独有 3 个，2 个文件不同。',
  ],
  ['提交丢失', { kind: 'lost', oid: oid('b'), current: null }, '找不到原来的提交', '尚无提交'],
  [
    '不能读取',
    { kind: 'unknown', oid: oid('b'), reason: failure('GIT_MISSING', '没有找到 Git。') },
    '无法核对',
    '没有找到 Git。',
  ],
]

test.each(versions)('代码版本：%s', async (_, version, label, text) => {
  await resume(new Desk(), plan({ version }))
  expect(state('代码版本')).toHaveTextContent(label)
  expect(state('代码版本')).toHaveTextContent(text)
})

const folder = 'D:\\work\\Harbor-review-bbbbbbb'
const intact: MaterialCheck = {
  savedPath: folder,
  currentPath: folder,
  presence: 'present',
  state: 'confirmed',
  savedOid: oid('b'),
  currentOid: oid('b'),
  filePresent: true,
}

test.each<[string, Partial<MaterialCheck>]>([
  ['已确认', {}],
  ['可以打开', { state: 'candidate', filePresent: null }],
  ['找不到资料', { presence: 'missing', filePresent: null }],
  ['文件已不在', { filePresent: false }],
  ['已被忽略', { state: 'ignored' }],
  ['关联的版本已改', { currentOid: oid('c') }],
  ['位置已改变', { currentPath: 'D:\\work\\归档' }],
])('关联资料：%s', async (label, change) => {
  await resume(new Desk(), plan({ material: { ...intact, ...change } }))
  expect(state('关联资料')).toHaveTextContent(label)
})
