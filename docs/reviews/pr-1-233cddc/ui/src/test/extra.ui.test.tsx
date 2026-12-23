import { act, screen, waitFor, within } from '@testing-library/react'
import { expect, test } from 'vitest'
import { Desk } from './desk'
import { bookmark, card, material, overview, project, root, task } from './fixtures'

// The first save and the second save both update the same mark without any intervening file, directory or template changes.
test.each(['资料', '任务'])('默认选中%s并首次保存后，换标签更新同一书签应保留已有定位', async kind => {
  const desk = new Desk({ view: project({ materials: [material({ title: '审查报告' })] }) })
  desk.board.tasks = [task()]
  desk.on('save_bookmark', ({ draft }) => {
    const saved = bookmark({ ...draft, id: draft.id ?? 'new' })
    desk.overview = overview({ projects: [card()], bookmarks: [saved] })
    void desk.tell({ kind: 'catalog' })
    return saved
  })
  const user = desk.open()
  const rail = await screen.findByRole('navigation', { name: '项目与书签' })
  await user.click(within(rail).getByRole('button', { name: 'Harbor' }))
  const save = async () => {
    await user.click(screen.getByRole('button', { name: '保存位置' }))
    const dialog = within(await screen.findByRole('dialog', { name: '保存位置' }))
    await user.type(dialog.getByLabelText('下一步'), '继续核对')
    await user.click(dialog.getByRole('button', { name: '保存' }))
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
    return desk.got('save_bookmark').at(-1).draft
  }
  const fromTask = kind === '任务'
  if (fromTask) await user.click(await screen.findByRole('button', { name: '任务与服务' }))
  const name = fromTask ? /^启动演示/ : /^审查报告/
  expect(await screen.findByRole('button', { name, pressed: true })).toBeVisible()
  const initial = fromTask ? { taskId: 'demo' } : { materialId: 'review' }
  expect(await save()).toMatchObject(initial)
  await waitFor(() => expect(within(rail).getByText('继续核对')).toBeVisible())
  await user.click(screen.getByRole('button', { name: /^本地改动/ }))
  const updated = await save()
  expect(updated.id).toBe('new')
  expect(updated).toMatchObject(initial)
})

test('移除预览打开后，迟到的跨工作区书签保存完成，应刷新预览或暂停确认', async () => {
  const reports = { ...root, id: 'reports', path: 'D:\\reports' }
  const roots = [root, reports]
  const entry = material({ title: '审查报告', path: 'D:\\reports\\notes', state: 'confirmed' })
  const desk = new Desk({
    view: project({ materials: [entry] }),
    overview: overview({ projects: [card()], roots }),
  })
  const late = Promise.withResolvers<unknown>()
  const mark = bookmark({ materialId: entry.id, material: 'notes', note: '查看资料' })
  desk.on('save_bookmark', () => late.promise)
  desk.on('root_usage', () => ({
    projects: 0, bookmarks: 0, tasks: 0, reviews: 1,
    detachedBookmarks: desk.overview.bookmarks.length,
  }))
  const user = desk.open()
  const rail = within(await screen.findByRole('navigation', { name: '项目与书签' }))
  await user.click(rail.getByRole('button', { name: 'Harbor' }))
  await user.click(await screen.findByRole('button', { name: /^审查报告/ }))
  await user.click(screen.getByRole('button', { name: '保存位置' }))
  const edit = within(screen.getByRole('dialog'))
  await user.type(edit.getByLabelText('下一步'), '查看资料')
  await user.click(edit.getByRole('button', { name: '保存' }))
  await waitFor(() => expect(desk.got('save_bookmark')[0]?.draft.materialId).toBe(entry.id))
  await user.click(edit.getByRole('button', { name: '取消' }))
  await user.click(rail.getByRole('button', { name: 'reports' }))
  await user.click(await screen.findByRole('button', { name: '移除工作区…' }))
  const dialog = within(await screen.findByRole('dialog', { name: '移除工作区' }))
  expect(await dialog.findByText(/1 条确认/)).toBeVisible()
  expect(dialog.queryByText(/其他工作区/)).toBeNull()
  desk.overview = overview({ projects: [card()], roots, bookmarks: [mark] })
  await act(async () => late.resolve(mark))
  await desk.tell({ kind: 'catalog' })
  await rail.findByText('查看资料')
  await waitFor(() => {
    const active = dialog.queryByRole('button', { name: '移除' }) as HTMLButtonElement | null
    expect(!active || active.disabled || !!dialog.queryByText(/其他工作区还有 1 个书签/)).toBe(true)
  })
})
