import { expect, test } from 'vitest'
import { ago, baseName, count, fileSize } from './format'

const at = (...parts: [number, number, number, number, number]) => new Date(...parts).getTime()

test('时间越久远写得越简略', () => {
  const now = at(2026, 6, 15, 0, 30)
  expect(ago(now - 20_000, now)).toBe('刚刚')
  // 几分钟前跨过了午夜，仍然按分钟说。
  expect(ago(at(2026, 6, 14, 23, 58), now)).toBe('32 分钟前')
  expect(ago(at(2026, 6, 14, 9, 5), now)).toBe('昨天 09:05')
  expect(ago(at(2026, 6, 13, 23, 59), now)).toBe('7月13日')
  expect(ago(at(2025, 11, 31, 8, 0), now)).toBe('2025年12月31日')
  expect(ago(at(2026, 6, 15, 8, 0), at(2026, 6, 15, 23, 0))).toBe('今天 08:00')
})

test('时钟回拨时不显示负数', () => {
  expect(ago(at(2026, 6, 15, 12, 5), at(2026, 6, 15, 12, 0))).toBe('刚刚')
})

test('回拨得多时照实写出记下的时间，不说成刚刚', () => {
  const now = at(2026, 6, 15, 12, 0)
  expect(ago(at(2026, 6, 15, 15, 30), now)).toBe('今天 15:30')
  expect(ago(at(2026, 6, 16, 12, 5), now)).toBe('7月16日')
  expect(ago(at(2027, 0, 2, 8, 0), now)).toBe('2027年1月2日')
})

test('数量和大小', () => {
  expect(count(1024)).toBe('1,024')
  expect([1023, 1024, 1536, 5 * 1024 * 1024].map(fileSize)).toEqual([
    '1023 B',
    '1.0 KB',
    '1.5 KB',
    '5.0 MB',
  ])
})

test('两种系统的路径都取最后一段', () => {
  expect(baseName('D:\\work\\Harbor')).toBe('Harbor')
  expect(baseName('/home/dev/港口/')).toBe('港口')
  expect(baseName('D:\\')).toBe('D:')
})
