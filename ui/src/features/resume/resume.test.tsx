import { screen, waitFor, within } from '@testing-library/react'
import { expect, test } from 'vitest'
import type { MaterialCheck, ResumePlan, VersionCheck } from '../../bridge/types'
import { Desk, failure } from '../../test/desk'
import { bookmark, card, commit, material, oid, overview, project } from '../../test/fixtures'

const report = material({ id: 'report', title: '审查报告' })

function plan(change: Partial<ResumePlan> = {}): ResumePlan {
  const directory = 'D:\\work\\Harbor'
  return {
    bookmark: bookmark(),
    project: 'Harbor',
    directory: { saved: directory, current: directory, presence: 'present' },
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
