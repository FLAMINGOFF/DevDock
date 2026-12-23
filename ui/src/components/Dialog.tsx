import { type ReactNode, type SubmitEvent, useId, useLayoutEffect, useRef } from 'react'
import { Button } from './Button'

interface Props {
  title: string
  children: ReactNode
  /** 确认按钮的文字。不提供时只能关闭。 */
  action?: string
  danger?: boolean
  busy?: boolean
  disabled?: boolean
  onConfirm?: () => void
  onClose: () => void
  /** 取消和确认之外的另一个选择。 */
  other?: ReactNode
}

/** 模态对话框。按 Esc 等同于取消。打开后聚焦带有 `data-focus` 的控件。 */
export function Dialog(props: Props) {
  const { title, children, action, danger, busy, disabled, onConfirm, onClose, other } = props
  const ref = useRef<HTMLDialogElement>(null)
  const heading = useId()
  useLayoutEffect(() => {
    const dialog = ref.current
    dialog?.showModal()
    dialog?.querySelector<HTMLElement>('[data-focus]')?.focus()
    // 移除之前先关闭，焦点才会回到打开它的按钮。
    return () => dialog?.close()
  }, [])
  const submit = (event: SubmitEvent) => {
    event.preventDefault()
    if (!busy && !disabled) onConfirm?.()
  }
  return (
    <dialog
      ref={ref}
      aria-labelledby={heading}
      onCancel={event => {
        event.preventDefault()
        onClose()
      }}
      onClose={() => {
        if (!ref.current?.open) onClose()
      }}
    >
      <form className="dialog" onSubmit={submit}>
        <h2 id={heading}>{title}</h2>
        {children}
        <div className="bar end">
          <Button onClick={onClose}>{action ? '取消' : '关闭'}</Button>
          {other}
          {action && (
            <Button
              type="submit"
              kind={danger ? 'danger' : 'primary'}
              busy={busy}
              disabled={disabled}
            >
              {action}
            </Button>
          )}
        </div>
      </form>
    </dialog>
  )
}
