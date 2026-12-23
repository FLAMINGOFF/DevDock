import { screen, within } from '@testing-library/react'
import { expect, test } from 'vitest'
import { Desk } from '../test/desk'
import { card, changes, overview, project, root, tree } from '../test/fixtures'

async function openHarbor(desk: Desk) {
  const user = desk.open()
  const rail = await screen.findByRole('navigation', { name: '项目与书签' })
  await user.click(within(rail).getByRole('button', { name: 'Harbor' }))
  await screen.findByRole('heading', { name: 'Harbor' })
  return user
}

test('工作树有变化时只重新读取它的改动', async () => {
  const desk = new Desk({
    view: project({
      worktrees: [
        tree(),
        tree({ id: 'hotfix', path: 'D:\\work\\Harbor-hotfix', main: false, branch: null }),
      ],
    }),
  })
  await openHarbor(desk)
  expect(await screen.findAllByText('无改动')).toHaveLength(2)
  const read = desk.got('get_project').length

  desk.on('worktree_status', ({ worktreeId }) => changes(worktreeId, [{ untracked: true }]))
  await desk.tell({ kind: 'worktree', projectId: 'harbor', worktreeId: 'hotfix' })
  expect(await screen.findByText('未跟踪 1')).toBeVisible()
  expect(screen.getAllByText('无改动')).toHaveLength(1)
  expect(desk.got('get_project')).toHaveLength(read)
})

test('丢过通知时全部重新读取', async () => {
  const desk = new Desk()
  await openHarbor(desk)
  await desk.tell({ kind: 'catalog' })

  desk.view = project({ project: card({ name: '港口' }) })
  await desk.tell({ kind: 'catalog' })
  expect(screen.getByRole('heading', { name: 'Harbor' })).toBeVisible()
  await desk.tell({ kind: 'catalog' }, 2)
  expect(await screen.findByRole('heading', { name: '港口' })).toBeVisible()
})

test('扫描结束后，正在看的项目会显示目录已经移走', async () => {
  const desk = new Desk()
  await openHarbor(desk)
  desk.view = project({ presence: 'missing', worktrees: [tree({ presence: 'missing' })] })

  await desk.tell({ kind: 'scan', rootId: root.id, running: true })
  expect(screen.queryByText('找不到这个项目的目录')).toBeNull()
  await desk.tell({ kind: 'scan', rootId: root.id, running: false })
  expect(await screen.findByText('找不到这个项目的目录')).toBeVisible()
  // 目录不在了，就没有可以打开或保存的位置。
  expect(screen.queryByRole('button', { name: '打开目录' })).toBeNull()
  expect(screen.queryByRole('button', { name: '保存位置' })).toBeNull()
})

test('样例与真实工作区使用各自的数据', async () => {
  const desk = new Desk().on('open_sample', () => null)
  desk.on('overview', ({ space }) =>
    space === 'sample'
      ? overview({ projects: [card({ name: '样例项目' })] })
      : overview({ roots: [], projects: [] }),
  )
  const user = desk.open()
  await user.click(await screen.findByRole('button', { name: '打开样例' }))
  expect(await screen.findByText('样例工作区 · 内容全部虚构')).toBeVisible()
  expect(screen.getAllByText('样例项目').length).toBeGreaterThan(0)

  await user.click(screen.getByRole('button', { name: '返回我的工作区' }))
  expect(await screen.findByRole('button', { name: '添加工作区' })).toBeVisible()
  expect(screen.queryByText('样例项目')).toBeNull()
  expect(desk.got('subscribe').map(args => args.space)).toEqual(['local', 'sample', 'local'])
})
