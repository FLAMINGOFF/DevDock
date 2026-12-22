import { fireEvent, screen, waitFor, within } from '@testing-library/react'
import { expect, test } from 'vitest'
import type { SearchHit } from '../bridge/types'
import { Desk } from './desk'
import { bookmark, material, project, run, task } from './fixtures'

async function openHarbor(desk: Desk) {
  const user = desk.open()
  const rail = await screen.findByRole('navigation', { name: '项目与书签' })
  await user.click(within(rail).getByRole('button', { name: 'Harbor' }))
  await screen.findByRole('heading', { name: 'Harbor', level: 1 })
  return user
}

test('运行期间编辑就绪路径，原进程的成功结果不能标在新路径上', async () => {
  const desk = new Desk()
  const live = run({ revision: 1, phase: 'ready', listening: 'owned', health: { state: 'passed' } })
  desk.board.tasks = [task({ run: live })]
  desk.on('watch_run', () => new Promise(() => {}))
  desk.on('save_task', ({ draft }) => {
    // 核心只改任务模板。原进程仍然使用启动时的第 1 版检查规则。
    desk.board.tasks = [task({ revision: 2, name: draft.name, spec: draft.spec, run: live })]
    return live.taskId
  })
  const user = await openHarbor(desk)
  await user.click(await screen.findByRole('button', { name: '任务与服务' }))
  expect((await screen.findByText('GET /health')).closest('li')).toHaveTextContent('符合')
  await user.click(screen.getByRole('button', { name: '编辑任务' }))
  const dialog = within(screen.getByRole('dialog'))
  const path = dialog.getByLabelText('路径')
  await user.clear(path)
  await user.type(path, '/other')
  await user.type(dialog.getByLabelText('名称'), '新模板')
  await user.click(dialog.getByRole('button', { name: '保存' }))
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
  expect(desk.got('save_task')[0].draft.spec.ready.path).toBe('/other')
  await desk.tell({ kind: 'tasks', projectId: 'harbor' })
  await screen.findByRole('button', { name: /^启动演示新模板/ })
  expect(screen.queryByText('GET /other')?.closest('li')?.textContent ?? '').not.toContain('符合')
})

test.each(['资料', '任务'])('直接保存默认选中的%s时应传递其编号', async kind => {
  const desk = new Desk({ view: project({ materials: [material({ title: '审查报告' })] }) })
  desk.board.tasks = [task()]
  desk.on('save_bookmark', ({ draft }) => bookmark({ ...draft, id: 'new' }))
  const user = await openHarbor(desk)
  if (kind === '任务') {
    await user.click(await screen.findByRole('button', { name: '任务与服务' }))
  }
  const name = kind === '任务' ? /^启动演示/ : /^审查报告/
  expect(await screen.findByRole('button', { name, pressed: true })).toBeVisible()
  // 已经有一条选中的记录，不再点它。
  await user.click(screen.getByRole('button', { name: '保存位置' }))
  await user.click(within(screen.getByRole('dialog')).getByRole('button', { name: '保存' }))
  await waitFor(() => expect(desk.got('save_bookmark')).toHaveLength(1))
  expect(desk.got('save_bookmark')[0].draft).toMatchObject(
    kind === '任务' ? { taskId: 'demo' } : { materialId: 'review' },
  )
})

test('新的搜索还在等待结果时按回车，不应打开上一轮命中的项目', async () => {
  const desk = new Desk()
  const hit: SearchHit = {
    kind: 'project', projectId: 'harbor', project: 'Harbor', title: 'Harbor',
    worktreeId: null, materialId: null, detail: 'Harbor', exact: true,
  }
  const pending = Promise.withResolvers<{ hits: SearchHit[]; incomplete: boolean }>()
  desk.on('search', ({ text }) =>
    text === 'Harbor' ? { hits: [hit], incomplete: false } : pending.promise,
  )
  const user = desk.open()
  const box = await screen.findByRole('combobox', { name: '搜索' })
  await user.click(box)
  fireEvent.change(box, { target: { value: 'Harbor' } })
  await screen.findByRole('option', { name: /Harbor/, selected: true })
  fireEvent.change(box, { target: { value: 'Meadow' } })
  await waitFor(() => expect(desk.got('search').at(-1)?.text).toBe('Meadow'))
  await user.keyboard('{Enter}')
  pending.resolve({ hits: [], incomplete: false })
  expect(desk.got('open_project')).toEqual([])
})
