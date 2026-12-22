//! 底部状态行：最近一次操作的结果。

import { createContext, type ReactNode, useContext, useEffect, useMemo, useState } from 'react'
import type { OpenAction } from '../bridge/commands'
import { type Failure, toFailure } from '../bridge/errors'
import { useSpace } from '../bridge/space'
import type { OpenTarget } from '../bridge/types'

type Notice = { text: string } | { failure: Failure } | null

const SHOWN_FOR = 8_000

interface NoticeValue {
  notice: Notice
  say: (text: string) => void
  warn: (cause: unknown) => void
  clear: () => void
}

const NoticeContext = createContext<NoticeValue | null>(null)

export function NoticeProvider({ children }: { children: ReactNode }) {
  const [notice, setNotice] = useState<Notice>(null)
  useEffect(() => {
    // 出错的提示留到用户关闭，免得错过原因。
    if (!notice || 'failure' in notice) return
    const timer = setTimeout(() => setNotice(null), SHOWN_FOR)
    return () => clearTimeout(timer)
  }, [notice])
  const value = useMemo(
    () => ({
      notice,
      say: (text: string) => setNotice({ text }),
      warn: (cause: unknown) => setNotice({ failure: toFailure(cause) }),
      clear: () => setNotice(null),
    }),
    [notice],
  )
  return <NoticeContext value={value}>{children}</NoticeContext>
}

export function useNotice(): NoticeValue {
  const value = useContext(NoticeContext)
  if (!value) throw new Error('缺少 NoticeProvider')
  return value
}

/** 在文件管理器中显示，或用选定的编辑器打开。失败原因显示在状态行。 */
export function useOpen() {
  const { api } = useSpace()
  const { clear, warn } = useNotice()
  return (target: OpenTarget, action: OpenAction) => {
    clear()
    api.openTarget(target, action).catch(warn)
  }
}
