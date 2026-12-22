import { fireEvent, screen, within } from '@testing-library/react'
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
  const list = await screen.findByRole('listbox')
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
