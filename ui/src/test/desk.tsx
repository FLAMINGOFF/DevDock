//! 代替 Rust 端：按命令名应答界面的调用，并记下每一次调用。

import { QueryClientProvider } from '@tanstack/react-query'
import type { Channel } from '@tauri-apps/api/core'
import { mockIPC } from '@tauri-apps/api/mocks'
import { act, render } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { App } from '../app/App'
import { createClient } from '../app/client'
import type {
  AppError,
  Change,
  ErrorCode,
  Overview,
  ProjectView,
  RunView,
  TaskBoard,
  Update,
} from '../bridge/types'
import { changes, detail, overview, project } from './fixtures'

// biome-ignore lint/suspicious/noExplicitAny: 参数的形状由各个命令决定，由测试自己核对
type Args = any
type Answer = (args: Args) => unknown

/** 命令失败时 Rust 端传回的内容。 */
export function failure(code: ErrorCode, message: string): AppError {
  return { code, message, retryable: false, context: {} }
}

export class Desk {
  overview: Overview
  view: ProjectView
  board: TaskBoard = { tasks: [], suggestions: [], scripts: [] }
  /** 有任务在运行时关闭窗口，页面会从这里收到它们。 */
  askExit: Channel<RunView[]> | null = null
  readonly calls: { command: string; args: Args }[] = []
  private answers: Record<string, Answer>
  private listeners: Channel<Update>[] = []
  private seq = 0

  constructor(state: { overview?: Overview; view?: ProjectView } = {}) {
    this.view = state.view ?? project()
    this.overview = state.overview ?? overview({ projects: [this.view.project] })
    this.answers = {
      subscribe: ({ onUpdate }) => void this.listeners.push(onUpdate),
      overview: () => this.overview,
      get_project: () => this.view,
      refresh_project: ({ projectId }) => projectId,
      get_material: ({ materialId }) => {
        const material = this.view.materials.find(material => material.id === materialId)
        if (!material) throw failure('NOT_FOUND', '找不到这份资料。')
        return detail(material)
      },
      worktree_status: ({ worktreeId }) => changes(worktreeId),
      local_changes: ({ worktreeId }) => changes(worktreeId),
      history: () => this.view.commits,
      scan_report: () => null,
      search: () => ({ hits: [], incomplete: false }),
      task_board: () => this.board,
      active_runs: () => this.board.tasks.flatMap(({ run }) => (run && !run.end ? [run] : [])),
      watch_exit: ({ onRequest }) => {
        this.askExit = onRequest
      },
    }
  }

  /** 改变某个命令的应答。返回值可以是 Promise，抛出的对象会成为命令的失败原因。 */
  on(command: string, answer: Answer): this {
    this.answers[command] = answer
    return this
  }

  /** 某个命令收到过的参数，按先后排列。 */
  got(command: string): Args[] {
    return this.calls.filter(call => call.command === command).map(call => call.args)
  }

  /** 核心发来的变化通知。`lost` 表示在它之前丢失了多少条。 */
  async tell(change: Change, lost = 0) {
    this.seq += 1 + lost
    await act(async () => {
      for (const { onmessage } of this.listeners) onmessage({ seq: this.seq, change })
    })
  }

  /** 打开程序窗口。 */
  open() {
    mockIPC((command, args) => {
      this.calls.push({ command, args })
      return this.answers[command]?.(args)
    })
    const user = userEvent.setup()
    render(
      <QueryClientProvider client={createClient()}>
        <App />
      </QueryClientProvider>,
    )
    return user
  }
}
