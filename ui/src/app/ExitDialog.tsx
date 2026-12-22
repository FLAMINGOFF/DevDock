import { useMutation } from '@tanstack/react-query'
import { useEffect, useState } from 'react'
import { machine } from '../bridge/commands'
import type { RunView } from '../bridge/types'
import { Button } from '../components/Button'
import { Dialog } from '../components/Dialog'
import { Problem } from '../components/Problem'

/** 有任务在运行时，关闭窗口之前先问清楚。没有任务时直接退出，不会显示。 */
export function ExitDialog() {
  const [runs, setRuns] = useState<RunView[] | null>(null)
  useEffect(() => {
    machine
      .watchExit(runs => {
        setRuns(runs)
        // 告诉核心已经显示，否则它会改用系统对话框。
        machine.exitShown().catch(() => {})
      })
      .catch(() => {})
  }, [])
  const quit = useMutation({ mutationFn: machine.quit })
  const hide = useMutation({
    mutationFn: machine.runInBackground,
    onSuccess: () => setRuns(null),
  })
  if (!runs) return null
  const failure = quit.error ?? hide.error
  return (
    <Dialog
      title="还有任务在运行"
      action={quit.isPending ? '正在停止…' : '停止并退出'}
      danger
      busy={quit.isPending}
      onConfirm={() => quit.mutate()}
      onClose={() => setRuns(null)}
      other={
        <Button busy={hide.isPending || quit.isPending} onClick={() => hide.mutate()}>
          留在后台运行
        </Button>
      }
    >
      <ul className="rows">
        {runs.map(run => (
          <li key={run.id} className="row">
            <div className="grow">
              <b>{run.name}</b>
              <div className="cap facts">
                <code>{run.directory}</code>
                {run.port !== null && <span>端口 {run.port}</span>}
              </div>
            </div>
          </li>
        ))}
      </ul>
      <p className="cap">
        退出会先请这些程序停止，几秒后还没有结束就强制结束。留在后台时窗口收起，任务继续运行。
      </p>
      {failure && <Problem failure={failure} />}
    </Dialog>
  )
}
