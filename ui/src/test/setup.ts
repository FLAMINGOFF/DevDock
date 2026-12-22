import '@testing-library/jest-dom/vitest'
import { clearMocks } from '@tauri-apps/api/mocks'
import { cleanup } from '@testing-library/react'
import { afterEach } from 'vitest'

// jsdom 没有实现模态对话框和滚动。
HTMLDialogElement.prototype.showModal = function () {
  this.open = true
}
HTMLDialogElement.prototype.close = function () {
  if (!this.open) return
  this.open = false
  setTimeout(() => this.dispatchEvent(new Event('close')))
}
Element.prototype.scrollIntoView = () => {}

afterEach(() => {
  cleanup()
  clearMocks()
})
