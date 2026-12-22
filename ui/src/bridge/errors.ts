import type { AppError, ErrorCode } from './types'

/** 命令失败。界面依据 `code` 决定下一步，`message` 只用来显示。 */
export class Failure extends Error {
  readonly code: ErrorCode
  readonly retryable: boolean
  readonly context: Record<string, unknown>

  constructor(error: AppError) {
    super(error.message)
    this.code = error.code
    this.retryable = error.retryable
    this.context = error.context
  }
}

export function toFailure(cause: unknown): Failure {
  if (cause instanceof Failure) return cause
  if (isAppError(cause)) return new Failure(cause)
  const reason = cause instanceof Error ? cause.message : String(cause)
  return new Failure({
    code: 'INTERNAL',
    message: `操作没有完成：${reason}`,
    retryable: false,
    context: {},
  })
}

function isAppError(value: unknown): value is AppError {
  return typeof value === 'object' && value !== null && 'code' in value && 'message' in value
}
