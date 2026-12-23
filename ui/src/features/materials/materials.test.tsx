import { act, screen, waitFor, within } from '@testing-library/react'
import { expect, test } from 'vitest'
import type { MaterialView, ReviewDecision } from '../../bridge/types'
import { Desk, failure } from '../../test/desk'
import { card, commit, detail, material, NOW, oid, overview, project } from '../../test/fixtures'

const first = material({ id: 'first', folder: 'Harbor-review-bbbbbbb', title: '审查报告' })
const second = material({ id: 'second', folder: 'Harbor-test-bbbbbbb', title: '测试记录' })

async function open(desk: Desk) {
  const user = desk.open()
  const rail = await screen.findByRole('navigation', { name: '项目与书签' })
  await user.click(within(rail).getByRole('button', { name: 'Harbor' }))
  await screen.findByRole('group', { name: '筛选资料' })
  return user
}

/** 让假的核心像真的一样记住决定。 */
function remember(desk: Desk) {
  desk.on('review_material', async ({ materialId, decision }) => {
    const next: Record<ReviewDecision['kind'], Partial<MaterialView>> = {
      confirm: { state: 'confirmed', oid: decision.oid },
      ignore: { state: 'ignored' },
      reopen: { state: 'candidate' },
    }
    const change = next[(decision as ReviewDecision).kind]
    desk.view = {
      ...desk.view,
      materials: desk.view.materials.map(item =>
        item.id === materialId ? { ...item, ...change } : item,
      ),
    }
    void desk.tell({ kind: 'project', projectId: 'harbor' })
  })
}

test('同一提交的两份资料各自确认和忽略', async () => {
  const desk = new Desk({ view: project({ materials: [first, second] }) })
  remember(desk)
  const user = await open(desk)
  const sheet = () => screen.getByRole('article')
  expect(await screen.findByText('同一提交还有 1 份资料，各自单独确认。')).toBeVisible()

  await user.click(within(sheet()).getByRole('button', { name: '确认关联' }))
  expect(await within(sheet()).findByText('已确认')).toBeVisible()
  expect(within(sheet()).getByRole('heading')).toHaveTextContent('审查报告')
  // 带上界面显示的状态，核心据此发现资料是否在这期间变过。
  expect(desk.got('review_material')).toEqual([
    {
      space: 'local',
      projectId: 'harbor',
      materialId: 'first',
      seen: { state: 'candidate', oid: oid('b') },
      decision: { kind: 'confirm', oid: oid('b') },
    },
  ])

  await user.click(screen.getByRole('button', { name: /^测试记录/ }))
  await user.click(await within(sheet()).findByRole('button', { name: '忽略建议' }))
  // 忽略之后接着看剩下的那一份。
  await waitFor(() => expect(within(sheet()).getByRole('heading')).toHaveTextContent('审查报告'))
  expect(within(sheet()).getByText('已确认')).toBeVisible()

  await user.click(screen.getByRole('button', { name: '已忽略 1' }))
  await user.click(await within(sheet()).findByRole('button', { name: '恢复建议' }))
  expect(await screen.findByRole('button', { name: '已忽略 0' })).toBeVisible()
  expect(screen.getByRole('button', { name: '待确认 1' })).toBeVisible()
})

test('忽略正在预览的资料之后，不去下一份里找同名的文件', async () => {
  const desk = new Desk({ view: project({ materials: [first, second] }) })
  remember(desk)
  const file = { name: '报告.md', kind: 'file', size: 6, modifiedMs: NOW, text: true } as const
  desk.on('get_material', ({ materialId }) =>
    materialId === 'first'
      ? detail(first, { entries: [file] })
      : detail(second, { entries: [{ ...file, name: '记录.md' }] }),
  )
  desk.on('preview_file', () => ({ text: '结论', size: 6, truncated: false, encoding: 'UTF-8' }))
  const user = await open(desk)
  await user.click(await screen.findByRole('button', { name: '报告.md' }))
  expect(await screen.findByText('结论')).toBeVisible()
  await user.click(screen.getByRole('button', { name: '忽略建议' }))
  expect(await screen.findByRole('button', { name: '记录.md' })).toBeVisible()
  expect(screen.queryByRole('region', { name: /^预览/ })).toBeNull()
  expect(desk.got('preview_file').map(({ target }) => target.materialId)).not.toContain('second')
})

test.each(['确认关联', '忽略建议'])('「%s」的回应迟到时，正在看的资料和文件不变', async action => {
  const third = material({ id: 'third', folder: 'Harbor-notes-bbbbbbb', title: '会议记录' })
  const harbor = project({ materials: [first, second, third] })
  const meadow = project({ project: card({ id: 'meadow', name: 'Meadow' }), materials: [second] })
  const desk = new Desk({
    view: harbor,
    overview: overview({ projects: [harbor.project, meadow.project] }),
  })
  // 两份资料里有同名的文件，换过去就会重新读取。
  const file = { name: '报告.md', kind: 'file', size: 6, modifiedMs: NOW, text: true } as const
  const late = Promise.withResolvers<void>()
  desk.on('get_project', ({ projectId }) => (projectId === 'meadow' ? meadow : harbor))
  desk.on('get_material', ({ materialId }) =>
    detail(materialId === 'third' ? third : materialId === 'first' ? first : second, {
      entries: [file],
    }),
  )
  desk.on('preview_file', () => ({ text: '结论', size: 6, truncated: false, encoding: 'UTF-8' }))
  desk.on('review_material', () => late.promise)
  const user = await open(desk)
  await user.click(await screen.findByRole('button', { name: action }))
  await user.click(screen.getByRole('button', { name: /^会议记录/ }))
  await user.click(await screen.findByRole('button', { name: '报告.md' }))
  expect(await screen.findByText('结论')).toBeVisible()
  // 在同一个项目里换了资料，在另一个项目里也处理了一份，然后回来。
  const rail = within(screen.getByRole('navigation', { name: '项目与书签' }))
  await user.click(rail.getByRole('button', { name: 'Meadow' }))
  await user.click(await screen.findByRole('button', { name: action }))
  await user.click(rail.getByRole('button', { name: 'Harbor' }))
  await screen.findByText('结论')
  await act(async () => late.resolve())
  expect(await screen.findByText(/^已(确认|忽略) · 测试记录$/)).toBeVisible()
  expect(within(screen.getByRole('article')).getByRole('heading')).toHaveTextContent('会议记录')
  expect(screen.getByText('结论')).toBeVisible()
  const read = desk.got('preview_file').map(({ target }) => target.materialId)
  expect(new Set(read)).toEqual(new Set(['third']))
})

test('资料在这期间变过时不写入，并说明原因', async () => {
  const desk = new Desk({ view: project({ materials: [first] }) })
  desk.on('review_material', () => {
    throw failure('STALE', '这份资料刚刚变过，请看过最新内容再决定。')
  })
  const user = await open(desk)
  await user.click(await screen.findByRole('button', { name: '确认关联' }))
  expect(await screen.findByRole('alert')).toHaveTextContent('这份资料刚刚变过')
  expect(within(screen.getByRole('article')).getByText('待确认')).toBeVisible()
})

test('短号有歧义时列出全部可能，由用户选择', async () => {
  const unclear = material({ id: 'unclear', folder: 'Harbor-review-abcd', hint: 'abcd', oid: null })
  const desk = new Desk({ view: project({ materials: [unclear] }) })
  desk.on('get_material', () =>
    detail(unclear, {
      resolution: { kind: 'ambiguous', commits: [oid('c'), oid('d')], objects: 3 },
      commits: [commit('c', '调整泊位'), commit('d', '更新依赖')],
    }),
  )
  const user = await open(desk)
  expect(await screen.findByText('abcd 在本地对应 3 个对象，不能自动选择。')).toBeVisible()
  expect(screen.queryByRole('button', { name: '确认关联' })).toBeNull()
  await user.click(screen.getByRole('button', { name: '关联到 ddddddd' }))
  expect(desk.got('review_material')[0].decision).toEqual({ kind: 'confirm', oid: oid('d') })
})

test('手工添加的资料说明来源，名称里的日期不当作失效的线索', async () => {
  const folder = 'Harbor-backup-20261222'
  const added = material({ id: 'added', folder, hint: '20261222', oid: null, manual: true })
  const user = await open(new Desk({ view: project({ materials: [first, added] }) }))
  const entry = screen.getByRole('button', { name: new RegExp(`^${folder}`) })
  expect(within(entry).getByText('没有版本')).toBeVisible()
  await user.click(entry)
  expect(
    await screen.findByText(
      '这份资料由你手工添加，还没有选择版本。本地没有以 20261222 开头的提交。',
    ),
  ).toBeVisible()
})

test('资料目录后来登记成项目时，保留关联并请用户核对', async () => {
  const registered = { projectId: 'tool', project: '审查工具', worktree: false }
  const grown = material({ id: 'grown', title: '旧报告', state: 'confirmed', registered })
  const desk = new Desk({ view: project({ materials: [first, grown] }) })
  const user = await open(desk)
  const entry = screen.getByRole('button', { name: /^旧报告/ })
  expect(within(entry).getByText('已确认')).toBeVisible()
  expect(within(entry).getByText('请核对')).toBeVisible()
  expect(screen.queryByText(/原来的关联仍然保留/)).toBeNull()
  await user.click(entry)
  expect(screen.getByText(/^这个目录现在也是项目「审查工具」。/)).toBeVisible()
  await user.click(screen.getByRole('button', { name: '打开「审查工具」' }))
  expect(desk.got('open_project').at(-1)).toMatchObject({ projectId: 'tool' })
})

const place = { rootId: 'root', rel: '会议记录', path: 'D:\\work\\会议记录' }

test('手工添加的资料可以先不选版本', async () => {
  const desk = new Desk()
  desk.on('pick_place', () => place)
  desk.on('attach_material', () => 'notes')
  const user = await open(desk)
  await user.click(screen.getByRole('button', { name: '添加资料…' }))
  const dialog = await screen.findByRole('dialog', { name: '添加资料' })
  await user.click(within(dialog).getByRole('button', { name: '先添加，以后再选版本' }))
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
  expect(desk.got('attach_material')).toEqual([
    { space: 'local', projectId: 'harbor', rootId: 'root', rel: '会议记录', oid: null },
  ])
  expect(screen.getByText('已添加资料 会议记录')).toBeVisible()
})

test('添加资料的途中关掉对话框，迟到的结果不改变选择，也不关掉新打开的', async () => {
  const desk = new Desk({ view: project({ materials: [first, second] }) })
  const late = Promise.withResolvers<string>()
  desk.on('pick_place', () => place)
  desk.on('attach_material', () => late.promise)
  const user = await open(desk)
  const start = async () => {
    await user.click(screen.getByRole('button', { name: '添加资料…' }))
    return within(await screen.findByRole('dialog', { name: '添加资料' }))
  }
  await user.click(screen.getByRole('button', { name: /^测试记录/ }))
  const dialog = await start()
  await user.click(dialog.getByRole('button', { name: '先添加，以后再选版本' }))
  await user.click(dialog.getByRole('button', { name: '取消' }))
  await start()
  await act(async () => late.resolve('first'))
  expect(await screen.findByText('已添加资料 会议记录')).toBeVisible()
  expect(screen.getByRole('dialog', { name: '添加资料' })).toBeVisible()
  expect(within(screen.getByRole('article')).getByRole('heading')).toHaveTextContent('测试记录')
})
