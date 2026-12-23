import { act, screen, waitFor, within } from '@testing-library/react'
import { expect, test, vi } from 'vitest'
import type {
  Change,
  RelocationPreview,
  RemovalPreview,
  RootView,
  ScanReport,
} from '../../bridge/types'
import { Desk, failure } from '../../test/desk'
import { card, NOW, overview, project, root, tree } from '../../test/fixtures'

function report(change: Partial<ScanReport> = {}): ScanReport {
  return {
    rootId: root.id,
    generation: 1,
    finishedMs: NOW,
    completeness: 'complete',
    projects: [],
    linked: [],
    folders: [],
    skipped: [],
    missing: [],
    issues: [],
    ...change,
  }
}

async function open(desk: Desk, name: string) {
  const user = desk.open()
  const rail = await screen.findByRole('navigation', { name: '项目与书签' })
  await user.click(within(rail).getByRole('button', { name }))
  await screen.findByRole('heading', { name, level: 1 })
  return user
}

test('第一次启动：添加工作区并显示扫描进度，取消选择则什么也不做', async () => {
  const desk = new Desk({ overview: overview({ roots: [], projects: [] }) })
  desk.on('pick_root', () => null)
  const user = desk.open()
  const add = await screen.findByRole('button', { name: '添加工作区' })
  await user.click(add)
  await waitFor(() => expect(add).toBeEnabled())
  expect(desk.got('scan_root')).toEqual([])

  let latest: ScanReport | null = null
  let finish = () => {}
  desk.on('scan_report', () => latest)
  desk.on('pick_root', () => {
    desk.overview = overview({ roots: [{ ...root, scanning: true }], projects: [] })
    return root.id
  })
  desk.on('scan_root', ({ onEvent }) => {
    void desk.tell({ kind: 'scan', rootId: root.id, running: true })
    onEvent.onmessage({ kind: 'progress', generation: 1, folders: 1200, projects: 3 })
    return new Promise<void>(resolve => {
      finish = resolve
    })
  })
  await user.click(add)
  expect(await screen.findByText(/已查看 1,200 个目录，找到 3 个项目/)).toBeVisible()

  desk.overview = overview({ projects: [card({ gitAccess: 'ask' })] })
  latest = report({
    projects: [
      {
        projectId: 'harbor',
        name: 'Harbor',
        rel: 'Harbor',
        markers: ['git', 'go'],
        gitAccess: 'ask',
        linked: ['Harbor-hotfix'],
      },
    ],
  })
  finish()
  await desk.tell({ kind: 'scan', rootId: root.id, running: false })
  expect(await screen.findByText('另有 1 个工作树目录')).toBeVisible()
  expect(screen.getByRole('button', { name: '重新扫描' })).toBeEnabled()
})

test('扫描结束的通知先到、之前读的报告后到时，再读一次', async () => {
  const desk = new Desk()
  let answer = (_: ScanReport | null) => {}
  desk.on('scan_report', () => new Promise(resolve => (answer = resolve)))
  const user = desk.open()
  await user.click(await screen.findByRole('button', { name: 'work' }))
  await waitFor(() => expect(desk.got('scan_report')).toHaveLength(1))

  desk.on('scan_report', () => report())
  await desk.tell({ kind: 'scan', rootId: root.id, running: false })
  answer(null)
  expect(await screen.findByText('没有发现带项目标记的目录。')).toBeVisible()
  expect(desk.got('scan_report')).toHaveLength(2)
})

test('扫描途中目录又变了，由新的一轮给出结果，不当作出错', async () => {
  const desk = new Desk()
  const user = desk.open()
  await user.click(await screen.findByRole('button', { name: 'work' }))
  desk.on('scan_root', () => {
    throw failure('CANCELLED', '已开始新的扫描，本次结果不再写入。')
  })
  await user.click(await screen.findByRole('button', { name: '重新扫描' }))
  expect(desk.got('scan_root')).toHaveLength(1)
  expect(screen.queryByRole('alert')).toBeNull()

  desk.on('scan_root', () => {
    throw failure('ACCESS_DENIED', '工作区暂时无法访问。')
  })
  await user.click(screen.getByRole('button', { name: '重新扫描' }))
  expect(await screen.findByRole('alert')).toHaveTextContent('工作区暂时无法访问。')
})

test('没有做完的扫描不算完整扫描，时间停在上一次', async () => {
  const complete = new Date(2024, 0, 2, 9, 5).getTime()
  const desk = new Desk({ overview: overview({ roots: [{ ...root, scannedMs: complete }] }) })
  const issue = { rel: 'Harbor', code: 'ACCESS_DENIED' as const, message: '没有权限读取。' }
  desk.on('scan_report', () => report({ completeness: 'partial', issues: [issue] }))
  const user = desk.open()
  const page = () => within(screen.getByRole('main'))
  await user.click(await screen.findByRole('button', { name: 'work' }))
  expect(await screen.findByText(/有些目录没有读到，不算完整扫描/)).toBeVisible()
  expect(page().getByText(/^上次完整扫描：/)).toHaveTextContent('上次完整扫描：2024年1月2日')

  desk.on('scan_report', () => report({ completeness: 'cancelled' }))
  desk.overview = overview({ roots: [{ ...root, scannedMs: null }] })
  await desk.tell({ kind: 'scan', rootId: root.id, running: false })
  await desk.tell({ kind: 'catalog' })
  expect(await screen.findByText(/中途停止，不算完整扫描/)).toBeVisible()
  expect(await page().findByText('还没有完整扫描过')).toBeVisible()
  await user.click(screen.getByRole('button', { name: '设置' }))
  expect(await screen.findByRole('heading', { name: '设置' })).toBeVisible()
  expect(page().getByText('还没有完整扫描过')).toBeVisible()
})

test('页脚的时间对全部工作区都成立', async () => {
  const long = new Date(2024, 0, 2, 9, 5).getTime()
  const disk = { ...root, id: 'disk', path: 'E:\\disk', scannedMs: long }
  const desk = new Desk({ overview: overview({ roots: [root, disk] }) })
  desk.open()
  const foot = await screen.findByRole('contentinfo')
  await waitFor(() => expect(foot).toHaveTextContent(/^全部工作区上次完整扫描：2024年1月2日$/))

  const show = async (roots: RootView[]) => {
    desk.overview = overview({ roots })
    await desk.tell({ kind: 'catalog' })
  }
  await show([disk])
  await waitFor(() => expect(foot).toHaveTextContent(/^上次完整扫描：2024年1月2日$/))
  await show([root, { ...disk, scannedMs: null }])
  await waitFor(() => expect(foot).toHaveTextContent(/^有工作区还没有完整扫描过$/))
  // 第一次扫描还没有结束，不急着下结论。
  await show([root, { ...disk, scannedMs: null, scanning: true }])
  await waitFor(() => expect(foot).toHaveTextContent(/^$/))
})

test('得到许可之前不查询仓库', async () => {
  const asking = card({ gitAccess: 'ask', worktrees: 0, branch: null, head: null })
  const desk = new Desk({ view: project({ project: asking, worktrees: [], commits: [] }) })
  desk.on('set_git_access', ({ projectId }) => {
    desk.view = project()
    return { projectId, issue: null }
  })
  const user = await open(desk, 'Harbor')
  const allow = await screen.findByRole('button', { name: '允许读取 Git' })
  const queries = ['refresh_project', 'worktree_status', 'local_changes', 'history']
  expect(queries.flatMap(command => desk.got(command))).toEqual([])
  expect(screen.queryByRole('navigation', { name: '项目内容' })).toBeNull()

  await user.click(allow)
  expect(desk.got('set_git_access')).toEqual([
    { space: 'local', projectId: 'harbor', allowed: true },
  ])
  await desk.tell({ kind: 'project', projectId: 'harbor' })
  expect(await screen.findByRole('navigation', { name: '项目内容' })).toBeVisible()
  await waitFor(() => expect(desk.got('refresh_project')).toHaveLength(1))
})

test('许可已经保存但读不到仓库时说明原因，并能去设置 Git', async () => {
  const desk = new Desk({ overview: overview({ projects: [card({ gitAccess: 'ask' })] }) })
  desk.on('scan_report', () =>
    report({
      projects: [
        {
          projectId: 'harbor',
          name: 'Harbor',
          rel: 'Harbor',
          markers: ['git'],
          gitAccess: 'ask',
          linked: [],
        },
      ],
    }),
  )
  desk.on('set_git_access', ({ projectId }) => ({
    projectId,
    issue: failure('GIT_MISSING', '没有找到 Git。'),
  }))
  desk.on('tools', () => ({
    git: { program: null, custom: false, version: null, issue: null },
    editor: null,
    editors: [],
  }))
  const user = desk.open()
  await user.click(await screen.findByRole('button', { name: 'work' }))
  await user.click(await screen.findByRole('button', { name: '允许读取 Harbor 的 Git 状态' }))
  expect(await screen.findByRole('alert')).toHaveTextContent('没有找到 Git。')
  await user.click(screen.getByRole('button', { name: '设置 Git' }))
  expect(await screen.findByRole('heading', { name: '设置' })).toBeVisible()
})

test('普通目录列出文件，不出现分支、提交和改动', async () => {
  const notes = card({ name: '笔记', markers: [], branch: null, head: null, worktrees: 0 })
  const entry = { kind: 'file', size: 12, modifiedMs: NOW } as const
  const desk = new Desk({
    view: project({
      project: notes,
      worktrees: [],
      commits: [],
      entries: [
        { ...entry, name: '计划.md', text: true },
        { ...entry, name: '图.png', text: false },
      ],
    }),
  })
  desk.on('preview_file', () => ({
    text: '# 计划\n<b>先写测试</b>',
    size: 12,
    truncated: false,
    encoding: 'UTF-8',
  }))
  const user = await open(desk, '笔记')
  expect(screen.getByText('普通目录')).toBeVisible()
  const tabs = within(screen.getByRole('navigation', { name: '项目内容' }))
  expect(tabs.getAllByRole('button').map(tab => tab.textContent)).toEqual([
    '项目文件',
    '任务与服务',
  ])
  expect(screen.queryByRole('button', { name: '图.png' })).toBeNull()

  const scrolled = vi.spyOn(Element.prototype, 'scrollIntoView')
  await user.click(screen.getByRole('button', { name: '计划.md' }))
  // 内容只按文字显示，标记不会变成页面元素。
  expect(await screen.findByText(/<b>先写测试<\/b>/)).toBeVisible()
  expect(scrolled.mock.contexts).toEqual([screen.getByRole('region', { name: '预览 计划.md' })])
  expect(desk.got('refresh_project')).toEqual([])
})

test('移除工作区之前列出会删除的记录，有任务在运行时不移除', async () => {
  const desk = new Desk()
  const usage = { projects: 1, bookmarks: 2, tasks: 3, reviews: 4, detachedBookmarks: 0 }
  desk.on('root_usage', () => usage)
  desk.on('remove_root', () => {
    throw failure('RUN_ACTIVE', '还有任务在运行。请先停止它。')
  })
  const user = desk.open()
  await user.click(await screen.findByRole('button', { name: 'work' }))
  await user.click(await screen.findByRole('button', { name: '移除工作区…' }))
  const dialog = screen.getByRole('dialog', { name: '移除工作区' })
  const listed = /1 个项目、3 个任务、2 个书签、4 条确认、忽略或手工添加过的资料关联/
  expect(await within(dialog).findByText(listed)).toBeVisible()
  expect(within(dialog).getByText(/资料关联，以及任务的运行记录。这些记录不能恢复。/)).toBeVisible()
  expect(within(dialog).queryByText(/其他工作区/)).toBeNull()
  await user.click(within(dialog).getByRole('button', { name: '移除' }))
  expect(await within(dialog).findByText(/还有任务在运行/)).toBeVisible()

  desk.on('remove_root', () => {
    desk.overview = overview({ roots: [], projects: [] })
  })
  await user.click(within(dialog).getByRole('button', { name: '移除' }))
  expect(await screen.findByText(`已移除工作区 ${root.path}`)).toBeInTheDocument()
  expect(desk.got('remove_root')).toHaveLength(2)
})

test('其他工作区的书签会失去这里的资料时，移除之前也要说明', async () => {
  const desk = new Desk()
  const usage = { projects: 1, bookmarks: 0, tasks: 0, reviews: 1, detachedBookmarks: 2 }
  desk.on('root_usage', () => usage)
  const user = desk.open()
  await user.click(await screen.findByRole('button', { name: 'work' }))
  await user.click(await screen.findByRole('button', { name: '移除工作区…' }))
  expect(
    await screen.findByText(
      '其他工作区还有 2 个书签用到这里的资料。书签会保留，但不再记得是哪份资料和哪个文件。',
    ),
  ).toBeVisible()
})

/** 移除预览的内容。`seen` 是这份清单的指纹。 */
function removal(bookmarks: number, seen: string): RemovalPreview {
  return { projects: 1, bookmarks, tasks: 0, reviews: 0, detachedBookmarks: 0, seen }
}

/** 打开移除工作区的预览。 */
async function openRemoval(desk: Desk) {
  const user = desk.open()
  await user.click(await screen.findByRole('button', { name: 'work' }))
  await user.click(await screen.findByRole('button', { name: '移除工作区…' }))
  const dialog = within(screen.getByRole('dialog', { name: '移除工作区' }))
  const confirm = dialog.getByRole('button', { name: '移除' })
  await waitFor(() => expect(confirm).toBeEnabled())
  return { user, dialog, confirm }
}

test('移除预览打开之后记录有变化，读到新的清单才能确认', async () => {
  const desk = new Desk().on('root_usage', () => removal(1, 'first'))
  const { user, dialog, confirm } = await openRemoval(desk)
  const read = () => desk.got('root_usage').length
  const changes: Change[] = [
    { kind: 'catalog' },
    { kind: 'project', projectId: 'harbor' },
    { kind: 'tasks', projectId: 'harbor' },
    { kind: 'scan', rootId: root.id, running: false },
  ]
  for (const change of changes) {
    const before = read()
    await desk.tell(change)
    expect(read(), change.kind).toBe(before + 1)
  }
  // 重新读到的清单没有变，不打扰。
  await waitFor(() => expect(confirm).toBeEnabled())
  expect(dialog.queryByRole('alert')).toBeNull()

  const reading = Promise.withResolvers<RemovalPreview>()
  desk.on('root_usage', () => reading.promise)
  await desk.tell({ kind: 'catalog' })
  await waitFor(() => expect(confirm).toBeDisabled())
  await act(async () => reading.resolve(removal(2, 'second')))
  expect(await dialog.findByText(/2 个书签/)).toBeVisible()
  expect(dialog.getByRole('alert')).toHaveTextContent('会删除的记录有变化')
  expect(desk.got('remove_root')).toEqual([])
  await user.click(confirm)
  expect(desk.got('remove_root')).toEqual([{ space: 'local', rootId: root.id, seen: 'second' }])
})

test('数量相同、内容不同的清单也算有变化', async () => {
  const desk = new Desk().on('root_usage', () => removal(1, 'first'))
  const { dialog } = await openRemoval(desk)
  desk.on('root_usage', () => removal(1, 'second'))
  await desk.tell({ kind: 'catalog' })
  expect(await dialog.findByRole('alert')).toHaveTextContent('会删除的记录有变化')
})

test('确认时清单刚好变过，什么也不删，核对新的清单之后再移除', async () => {
  const desk = new Desk().on('root_usage', () => removal(1, 'first'))
  const { user, dialog, confirm } = await openRemoval(desk)
  desk.on('root_usage', () => removal(3, 'second'))
  desk.on('remove_root', ({ seen }) => {
    if (seen !== 'second') throw failure('STALE', '内容已经变化，请刷新后重试。')
    desk.overview = overview({ roots: [], projects: [] })
  })
  await user.click(confirm)
  expect(await dialog.findByText(/3 个书签/)).toBeVisible()
  expect(dialog.getByRole('alert')).toHaveTextContent('会删除的记录有变化')
  expect(screen.queryByText(/^已移除工作区/)).toBeNull()
  await user.click(confirm)
  expect(await screen.findByText(`已移除工作区 ${root.path}`)).toBeVisible()
  expect(desk.got('remove_root').map(args => args.seen)).toEqual(['first', 'second'])
})

test('清单读不到时不能移除，重试读到之后才可以', async () => {
  const desk = new Desk().on('root_usage', () => removal(1, 'first'))
  const { user, dialog, confirm } = await openRemoval(desk)
  desk.on('root_usage', () => {
    throw failure('STORE_FAILED', '数据库正忙。')
  })
  await desk.tell({ kind: 'catalog' })
  expect(await dialog.findByRole('alert')).toHaveTextContent('数据库正忙。')
  expect(confirm).toBeDisabled()
  desk.on('root_usage', () => removal(1, 'first'))
  await user.click(dialog.getByRole('button', { name: '重试' }))
  await waitFor(() => expect(confirm).toBeEnabled())
})

test('移除工作区或项目的途中去了别处，就留在那里', async () => {
  const other = card({ id: 'other', name: '别处' })
  const desk = new Desk({ overview: overview({ projects: [card(), other] }) })
  desk.on('get_project', ({ projectId }) =>
    project(projectId === 'other' ? { project: other } : {}),
  )
  const usage = { projects: 1, bookmarks: 0, tasks: 0, reviews: 0, detachedBookmarks: 0 }
  desk.on('root_usage', () => usage)
  const removing = Promise.withResolvers<void>()
  const hiding = Promise.withResolvers<void>()
  desk.on('remove_root', () => removing.promise).on('edit_project', () => hiding.promise)
  const user = await open(desk, 'Harbor')
  const rail = within(screen.getByRole('navigation', { name: '项目与书签' }))
  /** 去另一个项目，打开它的设置。 */
  const leave = async () => {
    await user.click(screen.getByRole('button', { name: '取消' }))
    await user.click(rail.getByRole('button', { name: '别处' }))
    await user.click(await screen.findByRole('button', { name: '项目设置' }))
  }
  const undisturbed = () => {
    expect(screen.getByRole('heading', { name: '别处', level: 1 })).toBeVisible()
    expect(screen.getByLabelText('显示名')).toHaveValue('别处')
  }

  await user.click(await screen.findByRole('button', { name: '项目设置' }))
  await user.click(screen.getByRole('button', { name: '从列表移除' }))
  await leave()
  await act(async () => hiding.resolve())
  expect(await screen.findByText(/^已从列表移除 Harbor/)).toBeVisible()
  undisturbed()

  await user.click(screen.getByRole('button', { name: '取消' }))
  await user.click(rail.getByRole('button', { name: 'work' }))
  await user.click(await screen.findByRole('button', { name: '移除工作区…' }))
  await waitFor(() => expect(screen.getByRole('button', { name: '移除' })).toBeEnabled())
  await user.click(screen.getByRole('button', { name: '移除' }))
  await leave()
  await act(async () => removing.resolve())
  expect(await screen.findByText(`已移除工作区 ${root.path}`)).toBeVisible()
  undisturbed()
})

test('项目设置只保存改过的，刚才还没保存完的不会被盖回去', async () => {
  const desk = new Desk()
  const saving = Promise.withResolvers<void>()
  desk.on('edit_project', () => saving.promise)
  const user = await open(desk, 'Harbor')
  const settings = await screen.findByRole('button', { name: '项目设置' })
  await user.click(settings)
  await user.clear(screen.getByLabelText('显示名'))
  await user.type(screen.getByLabelText('显示名'), '港口')
  await user.click(screen.getByRole('button', { name: '保存' }))
  await user.click(screen.getByRole('button', { name: '取消' }))

  // 新名称还没有保存完，再打开时显示的仍是原来的。
  await user.click(settings)
  expect(screen.getByLabelText('显示名')).toHaveValue('Harbor')
  await user.click(screen.getByLabelText('固定在项目列表最前面'))
  await user.click(screen.getByRole('button', { name: '保存' }))
  const edits = desk.got('edit_project').map(({ edit }) => edit)
  expect(edits).toEqual([{ name: '港口' }, { pinned: true }])
  await act(async () => saving.resolve())
})

test('只找到别的项目的工作树时，说明它属于哪个项目并能打开', async () => {
  const asking = card({ id: 'asking', name: '灯塔', path: 'D:\\else\\灯塔', gitAccess: 'ask' })
  const desk = new Desk({ overview: overview({ projects: [card(), asking] }) })
  desk.on('scan_report', () =>
    report({
      linked: [
        { rel: 'Harbor-hotfix', projectId: 'harbor' },
        { rel: '', projectId: 'asking' },
        // 扫描之后被移除的项目不再列出。
        { rel: 'gone', projectId: 'gone' },
      ],
    }),
  )
  const user = desk.open()
  await user.click(await screen.findByRole('button', { name: 'work' }))
  expect(await screen.findByText('这里没有单独的项目，只有其他项目的工作树。')).toBeVisible()
  expect(screen.getByText('Harbor-hotfix')).toBeVisible()
  expect(screen.getByText('属于项目「Harbor」')).toBeVisible()
  expect(screen.getByText('属于项目「灯塔」')).toBeVisible()
  expect(screen.getAllByText(/允许读取它的 Git 之后才会显示/)).toHaveLength(1)
  expect(screen.queryByText('gone')).toBeNull()
  await user.click(screen.getByRole('button', { name: '打开 Harbor' }))
  expect(await screen.findByRole('heading', { name: 'Harbor', level: 1 })).toBeVisible()
})

test('许可之后项目并入了别的项目，正在看的扫描结果跟着更新', async () => {
  const clone = card({ id: 'clone', name: '旧克隆', gitAccess: 'ask' })
  const desk = new Desk({ overview: overview({ projects: [card(), clone] }) })
  const found = [card(), clone].map(({ id, name, rel, markers, gitAccess }) => ({
    projectId: id,
    name,
    rel,
    markers,
    gitAccess,
    linked: [],
  }))
  desk.on('scan_report', () => report({ projects: found }))
  desk.on('set_git_access', () => {
    desk.overview = overview()
    desk.on('scan_report', () => report({ projects: found.slice(0, 1) }))
    void desk.tell({ kind: 'catalog' })
    return { projectId: 'harbor', issue: null }
  })
  const user = desk.open()
  await user.click(await screen.findByRole('button', { name: 'work' }))
  await user.click(await screen.findByRole('button', { name: '允许读取 旧克隆 的 Git 状态' }))
  await waitFor(() => expect(screen.queryByText('旧克隆')).toBeNull())
  const title = within(screen.getByRole('main')).getByRole('heading', { name: '项目' })
  await waitFor(() => expect(title.closest('summary')).toHaveTextContent(/^项目1$/))
})

test('目录早已从另一个工作区登记过时，登记之后也能直接打开', async () => {
  const inner = card({ id: 'notes', rootId: 'inner', name: '笔记', rel: '', markers: [] })
  const desk = new Desk()
  desk.on('scan_report', () => report({ folders: [{ rel: '里层/笔记', materialOf: [] }] }))
  desk.on('register_folder', () => {
    desk.overview = overview({ projects: [card(), inner] })
    void desk.tell({ kind: 'catalog' })
    return 'notes'
  })
  desk.on('get_project', () => project({ project: inner, worktrees: [], commits: [] }))
  const user = desk.open()
  await user.click(await screen.findByRole('button', { name: 'work' }))
  await user.click(await screen.findByRole('button', { name: '把 里层/笔记 登记为项目' }))
  await user.click(await screen.findByRole('button', { name: '打开' }))
  expect(await screen.findByRole('heading', { name: '笔记', level: 1 })).toBeVisible()
})

test('目录移走后，核对新位置再改绑', async () => {
  const gone = project({ presence: 'missing', worktrees: [tree({ presence: 'missing' })] })
  const desk = new Desk({ view: gone })
  const place = { rootId: root.id, rel: '归档/港口', path: 'D:\\work\\归档\\港口' }
  desk.on('refresh_project', () => {
    throw failure('PATH_MISSING', '找不到目录')
  })
  desk.on('pick_place', () => place)
  desk.on('preview_relocation', () => ({
    projectId: 'harbor',
    oldPath: 'D:\\work\\Harbor',
    place,
    sameName: false,
    commits: { known: 3, total: 4 },
    materials: 2,
    merges: '港口',
  }))
  const user = await open(desk, 'Harbor')
  await user.click(await screen.findByRole('button', { name: '选择新位置…' }))
  const dialog = await screen.findByRole('dialog', { name: '改用这个位置？' })
  for (const fact of [
    '记录过的 4 个提交，在新位置找到 3 个。',
    '目录名和原来不同，请确认是同一个项目。',
    '旁边 2 份资料会一起改到新位置。',
    /新位置已经登记为「港口」/,
  ]) {
    expect(within(dialog).getByText(fact)).toBeVisible()
  }
  expect(desk.got('relocate_project')).toEqual([])
  await user.click(within(dialog).getByRole('button', { name: '改用新位置' }))
  expect(desk.got('relocate_project')).toEqual([
    { space: 'local', projectId: 'harbor', rootId: root.id, rel: '归档/港口' },
  ])
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
})

test('确认新位置时情况刚好变过，不改绑，重新核对之后再确认', async () => {
  const gone = project({ presence: 'missing', worktrees: [tree({ presence: 'missing' })] })
  const place = { rootId: root.id, rel: '归档/Harbor', path: 'D:\\work\\归档\\Harbor' }
  const checked = (merges: string | null, seen: string): RelocationPreview => ({
    projectId: 'harbor',
    oldPath: 'D:\\work\\Harbor',
    place,
    sameName: true,
    commits: null,
    materials: 0,
    merges,
    seen,
  })
  const desk = new Desk({ view: gone }).on('pick_place', () => place)
  desk.on('preview_relocation', () => checked(null, 'first'))
  desk.on('relocate_project', ({ seen }) => {
    if (seen !== 'second') throw failure('STALE', '内容已经变化，请刷新后重试。')
  })
  const user = await open(desk, 'Harbor')
  await user.click(await screen.findByRole('button', { name: '选择新位置…' }))
  const dialog = within(await screen.findByRole('dialog', { name: '改用这个位置？' }))
  expect(dialog.queryByText(/合并/)).toBeNull()

  // 新位置刚刚被登记成另一个项目。重新核对失败时也不能确认。
  desk.on('preview_relocation', () => {
    throw failure('STORE_FAILED', '数据库正忙。')
  })
  const confirm = dialog.getByRole('button', { name: '改用新位置' })
  await user.click(confirm)
  expect(await dialog.findByRole('alert')).toHaveTextContent('数据库正忙。')
  expect(confirm).toBeDisabled()
  desk.on('preview_relocation', () => checked('港口', 'second'))
  await user.click(dialog.getByRole('button', { name: '重试' }))
  expect(await dialog.findByText(/新位置已经登记为「港口」/)).toBeVisible()
  expect(dialog.getByRole('alert')).toHaveTextContent('刚才核对的情况有变化')

  await user.click(confirm)
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
  expect(desk.got('relocate_project').map(args => args.seen)).toEqual(['first', 'second'])
})

test('监听跟随选中的工作树，离开项目时停止', async () => {
  const hotfix = tree({ id: 'hotfix', path: 'D:\\work\\Harbor-hotfix', main: false, branch: null })
  const desk = new Desk({ view: project({ worktrees: [tree(), hotfix] }) })
  const user = await open(desk, 'Harbor')
  await user.click(await screen.findByRole('button', { name: /^分离 HEAD/ }))
  await user.click(screen.getByRole('button', { name: '设置' }))
  await waitFor(() => {
    const watching = desk.calls
      .filter(({ command }) => command.endsWith('watch_project'))
      .map(({ command, args }) => args.worktreeId ?? command)
    expect(watching).toEqual(['main-tree', 'unwatch_project', 'hotfix', 'unwatch_project'])
  })
})

test('核对后发现目录属于另一个仓库时，转到那个项目', async () => {
  const desk = new Desk({
    overview: overview({
      projects: [card(), card({ id: 'hotfix', name: 'Harbor-hotfix' })],
    }),
  })
  desk.on('get_project', ({ projectId }) =>
    project({
      project: card(projectId === 'hotfix' ? { id: projectId, name: 'Harbor-hotfix' } : {}),
    }),
  )
  desk.on('refresh_project', () => 'harbor')
  const user = desk.open()
  const rail = await screen.findByRole('navigation', { name: '项目与书签' })
  await user.click(within(rail).getByRole('button', { name: 'Harbor-hotfix' }))
  expect(await screen.findByRole('heading', { name: 'Harbor', level: 1 })).toBeVisible()
})

test('仓库换过之后，确认才改绑，之后不再提示', async () => {
  const desk = new Desk()
  let bound = false
  desk.on('refresh_project', ({ projectId }) => {
    if (!bound) throw failure('REPO_CHANGED', '这个目录对应的仓库和之前登记的不同。')
    return projectId
  })
  desk.on('set_git_access', ({ projectId }) => {
    bound = true
    return { projectId, issue: null }
  })
  const user = await open(desk, 'Harbor')
  expect(await screen.findByRole('alert')).toHaveTextContent('仓库和之前登记的不同')
  expect(desk.got('set_git_access')).toEqual([])
  await user.click(screen.getByRole('button', { name: '确认使用现在的仓库' }))
  await waitFor(() => expect(screen.queryByRole('alert')).toBeNull())
})

test('确认之后仍然不能改绑时说明原因，处理好了再确认', async () => {
  const desk = new Desk()
  let bound = false
  desk.on('refresh_project', ({ projectId }) => {
    if (!bound) throw failure('REPO_CHANGED', '这个目录对应的仓库和之前登记的不同。')
    return projectId
  })
  const differ = failure('INVALID_INPUT', '有资料在两边的决定不同。')
  desk.on('set_git_access', ({ projectId }) => ({ projectId, issue: differ }))
  const user = await open(desk, 'Harbor')
  const confirm = () => screen.findByRole('button', { name: '确认使用现在的仓库' })
  await user.click(await confirm())
  expect(await screen.findByText('有资料在两边的决定不同。')).toBeVisible()
  // 重新核对的结果还是仓库不同，原因不会被它冲掉。
  await waitFor(() => expect(desk.got('refresh_project')).toHaveLength(2))
  expect(await screen.findByText(/仓库和之前登记的不同/)).toBeVisible()
  expect(screen.getByText('有资料在两边的决定不同。')).toBeVisible()

  desk.on('set_git_access', ({ projectId }) => {
    bound = true
    return { projectId, issue: null }
  })
  await user.click(await confirm())
  await waitFor(() => expect(screen.queryByRole('alert')).toBeNull())
})

test('正在看的目录换成别的仓库时直接给出确认，之后重新监听', async () => {
  const desk = new Desk()
  desk.on('set_git_access', ({ projectId }) => {
    desk.view = project()
    return { projectId, issue: null }
  })
  const user = await open(desk, 'Harbor')
  await waitFor(() => expect(desk.got('watch_project')).toHaveLength(1))
  desk.view = project({ issue: failure('REPO_CHANGED', '仓库和之前登记的不同。') })
  await desk.tell({ kind: 'project', projectId: 'harbor' })
  await user.click(await screen.findByRole('button', { name: '确认使用现在的仓库' }))
  await desk.tell({ kind: 'project', projectId: 'harbor' })
  await waitFor(() => expect(screen.queryByRole('alert')).toBeNull())
  await waitFor(() => expect(desk.got('watch_project')).toHaveLength(2))
})

test('不能监听时提示手动刷新，读不了仓库时只显示原因', async () => {
  const desk = new Desk()
  desk.on('watch_project', () => {
    throw failure('WATCH_FAILED', '无法监听这个目录的变化。')
  })
  await open(desk, 'Harbor')
  expect(await screen.findByText(/变化不能自动显示/)).toBeVisible()
  desk.view = project({ issue: failure('GIT_MISSING', '没有找到 Git。') })
  await desk.tell({ kind: 'project', projectId: 'harbor' })
  expect(await screen.findByRole('alert')).toHaveTextContent('没有找到 Git')
  expect(screen.queryByText(/变化不能自动显示/)).toBeNull()
})

test('工作树还登记在别的项目里时说明在哪里，确认合并后转到这个仓库的项目', async () => {
  const other = card({ id: 'clone', name: '旧克隆' })
  const desk = new Desk({ overview: overview({ projects: [card(), other] }) })
  let merged = false
  desk.on('get_project', ({ projectId }) => {
    if (projectId !== 'clone') {
      const held = { path: 'D:\\work\\旧克隆', projectId: 'clone', project: '旧克隆' }
      return project({ held: merged ? [] : [held] })
    }
    if (merged) throw failure('NOT_FOUND', '找不到这个项目。')
    return project({ project: other, worktrees: [tree({ id: 'clone-tree' })] })
  })
  desk.on('refresh_project', ({ projectId }) => {
    if (projectId === 'clone') throw failure('REPO_CHANGED', '仓库和之前登记的不同。')
    return projectId
  })
  desk.on('set_git_access', () => {
    merged = true
    desk.overview = overview()
    return { projectId: 'harbor', issue: null }
  })
  const user = await open(desk, 'Harbor')
  expect(await screen.findByText(/还登记在「旧克隆」里/)).toBeVisible()
  await user.click(screen.getByRole('button', { name: '打开「旧克隆」' }))
  expect(await screen.findByRole('heading', { name: '旧克隆', level: 1 })).toBeVisible()
  await user.click(await screen.findByRole('button', { name: '确认使用现在的仓库' }))
  expect(await screen.findByRole('heading', { name: 'Harbor', level: 1 })).toBeVisible()
  await desk.tell({ kind: 'project', projectId: 'harbor' })
  await waitFor(() => expect(screen.queryByText(/还登记在/)).toBeNull())
})

test('项目不在了就不再显示上次的内容', async () => {
  const desk = new Desk()
  const user = await open(desk, 'Harbor')
  desk.on('get_project', () => {
    throw failure('NOT_FOUND', '找不到这个项目。')
  })
  await desk.tell({ kind: 'project', projectId: 'harbor' })
  expect(await screen.findByRole('alert')).toHaveTextContent('找不到这个项目。')
  expect(screen.queryByRole('heading', { level: 1 })).toBeNull()
  await user.click(screen.getByRole('button', { name: '回到首页' }))
  expect(await screen.findByText('还没有打开过')).toBeVisible()
})
