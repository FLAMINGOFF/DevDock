import { expect, test } from 'vitest'
import type { LogBatch, LogLine } from '../../bridge/types'
import { append, EMPTY, MAX_CHARS, MAX_LINES } from './follow'

/** 从 `first` 开始的连续几行。 */
function lines(first: number, count: number, text = '行'): LogLine[] {
  return Array.from({ length: count }, (_, index) => ({
    seq: first + index,
    stream: 'stdout',
    text,
    cut: false,
  }))
}

function batch(lines: LogLine[], missed = 0): LogBatch {
  return { lines, open: [], missed, last: lines.at(-1)?.seq ?? 0, more: false }
}

test('中间省略的行标在原来的位置', () => {
  const before = append(EMPTY, batch(lines(1, 2)))
  const after = append(before, batch(lines(8, 1), 5))
  expect(after.rows.map(row => row.seq)).toEqual([1, 2, 3, 8])
  expect(after.rows[2]).toEqual({ seq: 3, missed: 5 })
  expect(after.dropped).toBe(0)
})

test('打开时已经不在的行算作开头', () => {
  const after = append(EMPTY, batch(lines(101, 1), 100))
  expect(after.rows).toHaveLength(1)
  expect(after.dropped).toBe(100)
})

test('只保留最近的行，去掉的行数包含其中省略的部分', () => {
  const first = append(EMPTY, batch(lines(1, 10)))
  const second = append(first, batch(lines(61, MAX_LINES), 50))
  expect(second.rows).toHaveLength(MAX_LINES)
  expect(second.rows[0]?.seq).toBe(61)
  expect(second.dropped).toBe(60)
})

test('行很长时按总长度限制', () => {
  const long = 'x'.repeat(MAX_CHARS / 4)
  const after = append(EMPTY, batch(lines(1, 6, long)))
  expect(after.rows.map(row => row.seq)).toEqual([3, 4, 5, 6])
  expect(after.dropped).toBe(2)
})
