import { act, screen, waitFor, within } from '@testing-library/react'
import { expect, test } from 'vitest'
import { Desk } from './desk'
import { card, detail, material, NOW, overview, project, tree } from './fixtures'

test('上一项目的关联确认迟到，不能改掉现在项目已经选中的资料和文件', async () => {
  const a = material({ id: 'a', title: '港口报告' })
  const b1 = material({ id: 'b1', folder: 'Meadow-one-bbbbbbb', title: '草地第一轮' })
  const b2 = material({ id: 'b2', folder: 'Meadow-two-bbbbbbb', title: '草地第二轮' })
  const harbor = project({ materials: [a] })
  const meadow = project({
    project: card({ id: 'meadow', name: 'Meadow' }),
    worktrees: [tree({ id: 'meadow-tree', name: 'Meadow', path: 'D:\\work\\Meadow' })],
    materials: [b1, b2],
  })
  const desk = new Desk({
    view: harbor,
    overview: overview({ projects: [harbor.project, meadow.project] }),
  })
  const file = { name: '报告.md', kind: 'file', size: 6, modifiedMs: NOW, text: true } as const
  const review = Promise.withResolvers<void>()
  desk.on('get_project', ({ projectId }) => (projectId === 'harbor' ? harbor : meadow))
  desk.on('get_material', ({ materialId }) => {
    if (materialId === a.id) return detail(a)
    return detail(materialId === b1.id ? b1 : b2, { entries: [file] })
  })
  desk.on('preview_file', ({ target }) => ({
    text: target.materialId === b2.id ? '第二轮正文' : '第一轮正文',
    size: 6,
    truncated: false,
    encoding: 'UTF-8',
  }))
  desk.on('review_material', () => review.promise)
  const user = desk.open()
  const rail = within(await screen.findByRole('navigation', { name: '项目与书签' }))
  await user.click(rail.getByRole('button', { name: 'Harbor' }))
  await user.click(await screen.findByRole('button', { name: '确认关联' }))
  await waitFor(() => expect(desk.got('review_material')[0]?.materialId).toBe('a'))
  await user.click(rail.getByRole('button', { name: 'Meadow' }))
  await user.click(await screen.findByRole('button', { name: /^草地第二轮/ }))
  await user.click(await screen.findByRole('button', { name: '报告.md' }))
  expect(await screen.findByText('第二轮正文')).toBeVisible()

  await act(async () => {
    review.resolve()
    await review.promise
  })
  // 使用同名文件，确保没有在另一份资料下重新打开它。
  expect(within(screen.getByRole('article')).getByRole('heading')).toHaveTextContent('草地第二轮')
  expect(screen.getByText('第二轮正文')).toBeVisible()
  expect(desk.got('preview_file').map(call => call.target.materialId)).not.toContain('b1')
})
