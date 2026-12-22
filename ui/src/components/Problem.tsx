import type { ReactNode } from 'react'
import { useNavigation } from '../app/navigation'
import type { AppError, ErrorCode } from '../bridge/types'
import { Button } from './Button'
import { Icon } from './Icon'

/** 到设置里才能解决的问题。 */
const IN_SETTINGS: Partial<Record<ErrorCode, string>> = {
  GIT_MISSING: '设置 Git',
  GIT_UNSUPPORTED: '设置 Git',
  EDITOR_NOT_SET: '选择编辑器',
}

interface Props {
  failure: Pick<AppError, 'code' | 'message'>
  retry?: () => void
  /** 针对这个问题的其他处理办法。 */
  children?: ReactNode
}

/** 说明出了什么问题，并给出下一步。 */
export function Problem({ failure, retry, children }: Props) {
  const { go } = useNavigation()
  const setting = IN_SETTINGS[failure.code]
  return (
    <div className="problem" role="alert">
      <Icon name="warning" />
      <p>{failure.message}</p>
      <div className="bar">
        {setting && <Button onClick={() => go({ page: 'settings' })}>{setting}</Button>}
        {children}
        {retry && (
          <Button icon="refresh" onClick={retry}>
            重试
          </Button>
        )}
      </div>
    </div>
  )
}
