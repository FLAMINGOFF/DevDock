import { expect, test } from 'vitest'
import { commit, material, oid, project, tree } from '../../test/fixtures'
import { choicesOf } from './choices'

test('只列出确实有提交可以比较的位置', () => {
  const view = project({
    worktrees: [
      tree(),
      tree({ id: 'empty', path: 'D:\\work\\empty', head: null }),
      tree({ id: 'gone', path: 'D:\\work\\gone', presence: 'missing' }),
    ],
    materials: [
      material({ title: '第一轮审查' }),
      material({ id: 'ignored', state: 'ignored' }),
      material({ id: 'unresolved', oid: null }),
      material({ id: 'lost', oid: oid('f') }),
    ],
  })
  const history = [commit('b', '修复重连'), commit('a', '初始')]
  const extra = [commit('a', '初始'), commit('c', '很早的提交')]
  const groups = choicesOf(view, history, extra)
  expect(groups.map(group => [group.label, group.choices.map(choice => choice.label)])).toEqual([
    ['工作树当前的提交', ['Harbor · main · bbbbbbb']],
    ['关联资料', ['第一轮审查 · bbbbbbb']],
    ['最近的提交', ['ccccccc 很早的提交', 'bbbbbbb 修复重连', 'aaaaaaa 初始']],
  ])
})
