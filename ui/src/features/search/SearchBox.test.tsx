import { fireEvent, screen, waitFor, within } from '@testing-library/react'
import { expect, test } from 'vitest'
import type { SearchHit } from '../../bridge/types'
import { Desk } from '../../test/desk'
import { detail, material, NOW, project } from '../../test/fixtures'

function hit(change: Partial<SearchHit>): SearchHit {
  return {
    kind: 'project',
    projectId: 'harbor',
    project: 'Harbor',
    worktreeId: null,
    materialId: null,
    title: 'Harbor',
    detail: 'D:\\work\\Harbor',
    exact: false,
    ...change,
  }
}

test('用键盘搜索并打开资料里的文件', async () => {
  const desk = new Desk({ view: project({ materials: [material()] }) })
  desk.on('search', () => ({
    hits: [hit({}), hit({ kind: 'file', materialId: 'review', title: '报告.md', detail: '审查' })],
    incomplete: true,
  }))
  const file = { name: '报告.md', kind: 'file', size: 6, modifiedMs: NOW, text: true } as const
  desk.on('get_material', () => detail(material(), { entries: [file] }))
  desk.on('preview_file', () => ({ text: '结论', size: 6, truncated: false, encoding: 'UTF-8' }))
  const user = desk.open()
  const box = await screen.findByRole('combobox', { name: '搜索' })
  await user.keyboard('{Control>}k{/Control}')
  expect(box).toHaveFocus()

  await user.keyboard('报告')
  const list = await screen.findByRole('listbox', { name: '搜索结果' })
  const current = () => within(list).getByRole('option', { selected: true })
  expect(await within(list).findAllByRole('option')).toHaveLength(2)
  expect(screen.getByText(/结果可能不完整/)).toBeVisible()
  await user.keyboard('{ArrowDown}')
  expect(current()).toHaveTextContent('报告.md')
  await user.keyboard('{ArrowDown}')
  expect(current()).toHaveTextContent('项目')
  await user.keyboard('{ArrowUp}')
  // 用输入法选词时按下的回车不算选择结果。
  fireEvent.keyDown(box, { key: 'Enter', isComposing: true })
  expect(list).toBeVisible()
  await user.keyboard('{Enter}')

  expect(await screen.findByText('结论')).toBeVisible()
  expect(desk.got('preview_file')[0].target).toEqual({
    kind: 'material',
    projectId: 'harbor',
    materialId: 'review',
    file: '报告.md',
  })
  expect(box).toHaveValue('')
  expect(screen.queryByRole('listbox')).toBeNull()
})

test('Esc 收起结果，没有找到时直接说明', async () => {
  const desk = new Desk()
  const user = desk.open()
  await user.type(await screen.findByRole('combobox', { name: '搜索' }), '不存在')
  expect(await screen.findByText('没有找到。')).toBeVisible()
  await user.keyboard('{Escape}')
  expect(screen.queryByText('没有找到。')).toBeNull()
})

function results() {
  return within(screen.getByRole('listbox', { name: '搜索结果' }))
}

function selected() {
  return results().getByRole('option', { selected: true })
}

/** 搜索「Harbor」已有结果。换成别的文字之后，结果由测试交出。 */
async function searching() {
  const desk = new Desk()
  const found = Promise.withResolvers<{ hits: SearchHit[]; incomplete: boolean }>()
  desk.on('search', ({ text }) =>
    text === 'Harbor'
      ? { hits: [hit({}), hit({ kind: 'worktree' })], incomplete: false }
      : found.promise,
  )
  const user = desk.open()
  const box = await screen.findByRole('combobox', { name: '搜索' })
  await user.click(box)
  fireEvent.change(box, { target: { value: 'Harbor' } })
  await waitFor(selected)
  return { desk, user, box, answer: found.resolve }
}

test('新的结果到达之前，回车和点击都不会打开上一次的结果', async () => {
  const { desk, user, box, answer } = await searching()
  fireEvent.change(box, { target: { value: 'Meadow' } })
  await waitFor(() => expect(desk.got('search').at(-1)?.text).toBe('Meadow'))
  expect(screen.getByText('正在查找…')).toBeInTheDocument()
  expect(results().queryByRole('option', { selected: true })).toBeNull()
  expect(box).not.toHaveAttribute('aria-activedescendant')
  await user.keyboard('{ArrowDown}{Enter}')
  for (const old of results().getAllByRole('option')) {
    expect(old).toHaveAttribute('aria-disabled', 'true')
    await user.click(old)
  }
  expect(desk.got('open_project')).toEqual([])
  // 点过之后结果还在原处，等新的到来。
  expect(results().getAllByRole('option')).toHaveLength(2)

  answer({ hits: [hit({ projectId: 'meadow', title: 'Meadow' })], incomplete: false })
  await waitFor(() => expect(selected()).toHaveTextContent('Meadow'))
  await user.click(box)
  await user.keyboard('{Enter}')
  expect(desk.got('open_project')).toEqual([{ space: 'local', projectId: 'meadow' }])
})

test('Esc 收起结果之后，回车不打开任何东西，方向键重新展开', async () => {
  const { desk, user, box } = await searching()
  await user.keyboard('{Escape}{Enter}')
  expect(desk.got('open_project')).toEqual([])
  expect(box).toHaveAttribute('aria-expanded', 'false')
  expect(box).not.toHaveAttribute('aria-activedescendant')
  await user.keyboard('{ArrowDown}')
  // 只是展开，还停在原来那一项。
  const [first, second] = results().getAllByRole('option')
  expect(first).toHaveAttribute('aria-selected', 'true')
  await user.keyboard('{ArrowDown}')
  expect(second).toHaveAttribute('aria-selected', 'true')
  expect(box).toHaveAttribute('aria-activedescendant', second?.id)
  await user.keyboard('{Enter}')
  expect(desk.got('open_project')).toHaveLength(1)
})
