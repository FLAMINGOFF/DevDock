import { screen, waitFor, within } from '@testing-library/react'
import { expect, test } from 'vitest'
import type { Comparison } from '../../bridge/types'
import { Desk } from '../../test/desk'
import { changes, commit, oid, project, tree } from '../../test/fixtures'

function comparison(change: Partial<Comparison> = {}): Comparison {
  return {
    from: commit('a', '初始'),
    to: commit('b', '修复重连'),
    ahead: 1,
    behind: 0,
    totals: { files: 1, added: 3, deleted: 1, binary: 0 },
    files: [{ path: 'main.go', oldPath: null, lines: { added: 3, deleted: 1 } }],
    next: null,
    ...change,
  }
}

async function open(desk: Desk, tab: '版本对比' | '本地改动') {
  desk.on('history', () => [commit('b', '修复重连'), commit('a', '初始')])
  const user = desk.open()
  const rail = await screen.findByRole('navigation', { name: '项目与书签' })
  await user.click(within(rail).getByRole('button', { name: 'Harbor' }))
  await user.click(await screen.findByRole('button', { name: new RegExp(`^${tab}`) }))
  return user
}

test('默认比较上一个提交与当前工作树，翻页时两端固定不变', async () => {
  const desk = new Desk()
  desk.on('compare_revisions', ({ offset }) =>
    offset === 0
      ? comparison({ totals: { files: 2, added: 5, deleted: 1, binary: 1 }, next: 1 })
      : comparison({
          totals: { files: 2, added: 5, deleted: 1, binary: 1 },
          files: [{ path: '图.png', oldPath: null, lines: null }],
        }),
  )
  const user = await open(desk, '版本对比')
  expect(await screen.findByRole('heading', { name: '2 个文件发生变化' })).toBeVisible()
  await user.click(screen.getByRole('button', { name: '继续列出（还有 1 个）' }))
  expect(await screen.findByText('图.png')).toBeVisible()
  expect(screen.queryByRole('button', { name: /^继续列出/ })).toBeNull()
  expect(desk.got('compare_revisions').map(({ from, to, offset }) => [from, to, offset])).toEqual([
    [{ kind: 'commit', oid: oid('a') }, { kind: 'worktree', worktreeId: 'main-tree' }, 0],
    // 分支可能在翻页之间前进，所以改用第一页给出的提交。
    [{ kind: 'commit', oid: oid('a') }, { kind: 'commit', oid: oid('b') }, 1],
  ])
})

test('两个工作树提交相同时，仍然分别列出各自的本地改动', async () => {
  const hotfix = tree({ id: 'hotfix', path: 'D:\\work\\Harbor-hotfix', main: false, branch: null })
  const desk = new Desk({ view: project({ worktrees: [tree(), hotfix] }) })
  desk.on('local_changes', ({ worktreeId }) =>
    changes(
      worktreeId,
      worktreeId === 'hotfix'
        ? [{ path: 'retry.go', unstaged: { kind: 'modified', lines: { added: 2, deleted: 0 } } }]
        : [],
    ),
  )
  desk.on('compare_revisions', ({ from }) =>
    from.kind === 'worktree'
      ? comparison({
          from: commit('b', '修复重连'),
          ahead: 0,
          totals: { files: 0, added: 0, deleted: 0, binary: 0 },
          files: [],
        })
      : comparison(),
  )
  const user = await open(desk, '版本对比')
  await user.selectOptions(
    await screen.findByLabelText('基准'),
    'Harbor-hotfix · 分离 HEAD · bbbbbbb',
  )
  expect(await screen.findByRole('heading', { name: '提交内容相同' })).toBeVisible()
  const linked = screen.getByRole('region', { name: 'Harbor-hotfix 的本地改动' })
  expect(await within(linked).findByText('retry.go')).toBeVisible()
  const main = screen.getByRole('region', { name: 'Harbor 的本地改动' })
  expect(await within(main).findByText('无改动')).toBeVisible()

  await user.click(screen.getByRole('button', { name: '互换两端' }))
  await waitFor(() =>
    expect(desk.got('compare_revisions').at(-1).to).toEqual({
      kind: 'worktree',
      worktreeId: 'hotfix',
    }),
  )
})

test('暂存与未暂存分开列出，已删除的文件不能定位', async () => {
  const desk = new Desk()
  desk.on('local_changes', ({ worktreeId }) =>
    changes(worktreeId, [
      {
        path: 'main.go',
        staged: { kind: 'modified', lines: { added: 1, deleted: 1 } },
        unstaged: { kind: 'modified', lines: { added: 8, deleted: 0 } },
      },
      { path: '旧.go', unstaged: { kind: 'deleted', lines: { added: 0, deleted: 9 } } },
      { path: '新.go', untracked: true },
    ]),
  )
  desk.on('open_target', () => null)
  const user = await open(desk, '本地改动')
  expect(await screen.findByRole('heading', { name: /^已暂存 1/ })).toBeVisible()
  expect(screen.getByRole('heading', { name: /^未暂存 2/ })).toBeVisible()
  expect(screen.getByRole('heading', { name: /^未跟踪 1/ })).toBeVisible()
  expect(screen.queryByRole('button', { name: '用编辑器打开 旧.go' })).toBeNull()

  await user.click(screen.getByRole('button', { name: '用编辑器打开 新.go' }))
  expect(desk.got('open_target')).toEqual([
    {
      space: 'local',
      target: { kind: 'worktree', projectId: 'harbor', worktreeId: 'main-tree', file: '新.go' },
      action: 'edit',
    },
  ])
})

test('从暂存区移除、但还留在磁盘上的文件，两组里都列出并能定位', async () => {
  const desk = new Desk()
  const kept = {
    path: '保留.go',
    staged: { kind: 'deleted', lines: { added: 0, deleted: 4 } },
    untracked: true,
  } as const
  desk.on('worktree_status', ({ worktreeId }) => changes(worktreeId, [kept]))
  desk.on('local_changes', ({ worktreeId }) => changes(worktreeId, [kept]))
  desk.on('open_target', () => null)
  const user = await open(desk, '本地改动')
  expect(await screen.findByRole('heading', { name: /^已暂存 1/ })).toBeVisible()
  expect(screen.getByRole('heading', { name: /^未跟踪 1/ })).toBeVisible()
  // 是同一个文件，只算一处改动。
  expect(screen.getByRole('button', { name: '本地改动1' })).toBeVisible()
  const reveal = screen.getAllByRole('button', { name: '在文件管理器中显示 保留.go' })
  expect(reveal).toHaveLength(2)
  for (const button of reveal) await user.click(button)
  expect(desk.got('open_target').map(({ target, action }) => [target.file, action])).toEqual([
    ['保留.go', 'reveal'],
    ['保留.go', 'reveal'],
  ])
})

test('没有逐个列出的目录单独成组，总数只说至少有多少', async () => {
  const desk = new Desk()
  const vendor = { path: 'vendor/', untracked: true, folder: true }
  const file = { path: '新.go', untracked: true }
  let files: { path: string; untracked: boolean }[] = [vendor, file]
  desk.on('worktree_status', ({ worktreeId }) => changes(worktreeId, files))
  desk.on('local_changes', ({ worktreeId }) => changes(worktreeId, files))
  await open(desk, '本地改动')
  expect(await screen.findByRole('heading', { name: /^未跟踪 1/ })).toBeVisible()
  expect(screen.getByRole('heading', { name: /^未跟踪的目录 1/ })).toBeVisible()
  expect(screen.getByRole('button', { name: '本地改动2+' })).toBeVisible()
  expect(screen.getByRole('button', { name: '在文件管理器中显示 vendor/' })).toBeVisible()
  expect(screen.queryByRole('button', { name: '用编辑器打开 vendor/' })).toBeNull()

  // 只有这样的目录时，也不能说没有改动。
  files = [vendor]
  await desk.tell({ kind: 'worktree', projectId: 'harbor', worktreeId: 'main-tree' })
  expect(await screen.findByRole('button', { name: '本地改动1+' })).toBeVisible()
  await waitFor(() => expect(screen.queryByRole('heading', { name: /^未跟踪 1/ })).toBeNull())
  // 工作树列表和本页标题旁各有一处。
  expect(screen.getAllByText('未跟踪目录 1')).toHaveLength(2)
  expect(screen.queryByText('无改动')).toBeNull()
})

test('编号有歧义时先由用户选定提交，再用于比较', async () => {
  const desk = new Desk()
  desk.on('compare_revisions', () => comparison())
  desk.on('resolve_revision', () => ({
    resolution: { kind: 'ambiguous', commits: [oid('c'), oid('d')], objects: 2 },
    commits: [commit('c', '调整泊位'), commit('d', '更新依赖')],
  }))
  const user = await open(desk, '版本对比')
  await user.selectOptions(await screen.findByLabelText('基准'), '查找其他提交…')
  const dialog = await screen.findByRole('dialog', { name: '选择基准版本' })
  await user.type(within(dialog).getByLabelText('版本'), 'cafe')
  expect(
    await within(dialog).findByText('cafe 对应 2 个本地对象，请选择其中一个提交。'),
  ).toBeVisible()
  const use = within(dialog).getByRole('button', { name: '使用这个版本' })
  expect(use).toBeDisabled()
  await user.click(within(dialog).getByRole('radio', { name: /调整泊位/ }))
  await user.click(within(dialog).getByRole('button', { name: '使用 ccccccc' }))
  await waitFor(() => expect(screen.getByLabelText('基准')).toHaveValue(oid('c')))
  expect(screen.getByLabelText('基准')).toHaveDisplayValue('ccccccc 调整泊位')
})
