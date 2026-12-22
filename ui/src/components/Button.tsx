import type { ComponentProps } from 'react'
import { Icon, type IconName } from './Icon'

interface Props extends ComponentProps<'button'> {
  icon?: IconName
  kind?: 'primary' | 'plain' | 'danger'
  /** 正在处理。此时不接受再次点击。 */
  busy?: boolean
}

export function Button({ icon, kind, busy = false, disabled, children, ...rest }: Props) {
  return (
    <button
      type="button"
      className={kind ? `act ${kind}` : 'act'}
      disabled={disabled || busy}
      aria-busy={busy || undefined}
      {...rest}
    >
      {icon && <Icon name={icon} />}
      {children}
    </button>
  )
}

/** 只有图标的按钮。`label` 同时作为名称和悬停提示。 */
export function IconButton({
  label,
  icon,
  ...rest
}: ComponentProps<'button'> & { label: string; icon: IconName }) {
  return (
    <button type="button" className="icon-act" aria-label={label} title={label} {...rest}>
      <Icon name={icon} />
    </button>
  )
}
