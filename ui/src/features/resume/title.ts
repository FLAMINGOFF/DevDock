import type { BookmarkView } from '../../bridge/types'

/** 书签在列表里的名称。没有写备注时，用它记住的资料或任务代替。 */
export function titleOf({ note, material, task }: BookmarkView): string {
  return note || material || task || '没有写下一步'
}
