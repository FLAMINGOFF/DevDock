import { focusManager, QueryClient } from '@tanstack/react-query'
import type { Failure } from '../bridge/errors'

declare module '@tanstack/react-query' {
  interface Register {
    defaultError: Failure
  }
}

/** 数据都在本机，与网络状态无关。失败原因由 Rust 端说明，是否重试由用户决定。 */
export function createClient(): QueryClient {
  return new QueryClient({
    defaultOptions: {
      queries: { networkMode: 'always', retry: false, refetchOnWindowFocus: false },
      mutations: { networkMode: 'always' },
    },
  })
}

/** 让页面的行为像桌面窗口，而不是浏览器标签页。 */
export function followWindow() {
  // 切换到别的程序时页面仍然可见，所以以窗口焦点为准，而不是默认的可见性。
  focusManager.setEventListener(changed => {
    const onFocus = () => changed()
    window.addEventListener('focus', onFocus)
    return () => window.removeEventListener('focus', onFocus)
  })
  if (import.meta.env.DEV) return
  // 浏览器自带的右键菜单只在编辑和复制文字时有用。
  window.addEventListener('contextmenu', event => {
    const editable = event.target instanceof Element && event.target.closest('input, textarea')
    if (!editable && !window.getSelection()?.toString()) event.preventDefault()
  })
}
