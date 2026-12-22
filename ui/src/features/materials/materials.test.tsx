import { screen, waitFor, within } from '@testing-library/react'
import { expect, test } from 'vitest'
import type { MaterialView, ReviewDecision } from '../../bridge/types'
import { Desk, failure } from '../../test/desk'
import { commit, detail, material, NOW, oid, project } from '../../test/fixtures'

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

test('手工添加的资料可以先不选版本', async () => {
  const desk = new Desk()
  const place = { rootId: 'root', rel: '会议记录', path: 'D:\\work\\会议记录' }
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
