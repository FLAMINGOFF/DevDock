import { useMutation } from '@tanstack/react-query'
import { type ReactNode, useState } from 'react'
import { useNavigation } from '../../app/navigation'
import { useNotice } from '../../app/notice'
import { useSpace } from '../../bridge/space'
import type { PortSignal, Ready, RunSummary, RunView, TaskView } from '../../bridge/types'
import { Button, IconButton } from '../../components/Button'
import { Tag, Time, type Tone } from '../../components/bits'
import { Dialog } from '../../components/Dialog'
import { count, duration } from '../../components/format'
import { Icon } from '../../components/Icon'
import { Problem } from '../../components/Problem'
import { useOutput } from './follow'
import { endReason, endState, KINDS, runState } from './labels'
import { RunDialog } from './RunDialog'
import { RunLog } from './RunLog'

interface Props {
  task: TaskView
  onEdit: () => void
  onCopy: () => void
}

/** 一个任务：命令、当前状态、输出和最近的运行。 */
export function TaskSheet({ task, onEdit, onCopy }: Props) {
  const { run } = task
  const output = useOutput(run?.id ?? null)
  const [dialog, setDialog] = useState<'run' | 'delete' | null>(null)
  const active = run !== null && run.phase !== 'ended'
  const service = task.spec.kind === 'service'
  return (
    <section className="sheet" aria-label={task.name}>
      <div className="line">
        <h2>{task.name}</h2>
        <div className="bar">
          <IconButton label="编辑任务" icon="edit" onClick={onEdit} />
          <IconButton label="复制任务" icon="copy" onClick={onCopy} />
          <IconButton
            label="删除任务"
            icon="trash"
            disabled={active}
            onClick={() => setDialog('delete')}
          />
        </div>
      </div>
      <pre className="command">{active ? run.command : task.command}</pre>
      <p className="cap facts">
        <span>{KINDS[task.spec.kind]}</span>
        <code>{task.directory}</code>
      </p>
      {active ? (
        <Running run={run} ready={task.spec.ready ?? null} />
      ) : (
        <>
          <LastResult task={task} />
          <div className="bar">
            <Button kind="primary" icon="play" onClick={() => setDialog('run')}>
              {service ? '启动…' : '运行…'}
            </Button>
          </div>
        </>
      )}
      {run && <RunLog key={run.id} output={output} live={!run.end} />}
      <History runs={task.history} kind={task.spec.kind} />
      {dialog === 'run' && (
        <RunDialog
          task={task}
          onEdit={() => {
            setDialog(null)
            onEdit()
          }}
          onClose={() => setDialog(null)}
        />
      )}
      {dialog === 'delete' && <DeleteTask task={task} onClose={() => setDialog(null)} />}
    </section>
  )
}

const LISTENING: Record<PortSignal, { label: string; tone?: Tone }> = {
  closed: { label: '还没有监听' },
  owned: { label: '由这次运行监听', tone: 'yes' },
  foreign: { label: '由其他程序监听', tone: 'warn' },
  unknown: { label: '归属未知', tone: 'warn' },
}

/** 进程、端口和就绪分开显示，其中一项正常不代表其他两项也正常。 */
function Running({ run, ready }: { run: RunView; ready: Ready | null }) {
  const { api } = useSpace()
  const { warn } = useNotice()
  const stop = useMutation({ mutationFn: (force: boolean) => api.stopRun(run.id, force) })
  const { label, tone } = runState(run)
  // 刚好自己结束了，不算出错。
  const failure = stop.error?.code === 'RUN_FINISHED' ? null : stop.error
  return (
    <>
      <ul className="signals">
        <Signal name="进程">
          <Tag tone={tone}>{label}</Tag>
          <span className="cap">
            <Time ms={run.startedMs} />
            启动
          </span>
        </Signal>
        {run.port !== null && run.listening && (
          <Signal name={`端口 ${run.port}`}>
            <Tag tone={LISTENING[run.listening].tone}>{LISTENING[run.listening].label}</Tag>
          </Signal>
        )}
        {ready && run.health && (
          <Signal name={`GET ${ready.path}`}>
            {run.health.state === 'passed' && <Tag tone="yes">符合</Tag>}
            {run.health.state === 'waiting' && <Tag>正在等待</Tag>}
            {run.health.state === 'failed' && (
              <>
                <Tag tone="warn">不符合</Tag>
                <span className="cap">{run.health.reason}</span>
              </>
            )}
          </Signal>
        )}
      </ul>
      {run.stopping === 'unresponsive' && (
        <div className="problem" role="alert">
          <Icon name="warning" />
          <p>
            程序没有响应停止请求。强制结束会立刻终止它和它启动的全部程序，没有保存的内容会丢失。
          </p>
          <div className="bar">
            <Button kind="danger" busy={stop.isPending} onClick={() => stop.mutate(true)}>
              强制结束
            </Button>
          </div>
        </div>
      )}
      <div className="bar">
        {run.url && (
          <Button kind="primary" icon="link" onClick={() => api.openRun(run.id).catch(warn)}>
            在浏览器打开
          </Button>
        )}
        <Button
          icon="stop"
          busy={run.stopping !== null || stop.isPending}
          onClick={() => stop.mutate(false)}
        >
          {run.stopping === 'asked' ? '正在停止…' : '停止'}
        </Button>
      </div>
      {failure && <Problem failure={failure} />}
    </>
  )
}

function Signal({ name, children }: { name: string; children: ReactNode }) {
  return (
    <li className="line">
      <span>{name}</span>
      <span className="facts">{children}</span>
    </li>
  )
}

function LastResult({ task }: { task: TaskView }) {
  const last = task.history[0]
  if (!last?.end) return null
  const { label, tone } = endState(task.spec.kind, last.end)
  const reason = endReason(last.end)
  const leftovers = task.run?.id === last.id ? task.run.leftovers : []
  return (
    <div className="stack-tight">
      <p className="facts">
        <Tag tone={tone}>{label}</Tag>
        {reason && <span>{reason}</span>}
        <span className="cap">用时 {duration(last.end.endedMs - last.startedMs)}</span>
      </p>
      {leftovers.length > 0 && (
        <p className="cap">
          主程序退出后，它启动的 {leftovers.join('、')} 还在运行，已经一并结束。
        </p>
      )}
    </div>
  )
}

function History({ runs, kind }: { runs: RunSummary[]; kind: TaskView['spec']['kind'] }) {
  if (runs.length === 0) return null
  return (
    <details>
      <summary>
        <Icon name="arrow" />
        最近 {count(runs.length)} 次运行
      </summary>
      <ul className="rows">
        {runs.map(run => {
          const { label, tone } = endState(kind, run.end)
          const reason = run.end && endReason(run.end)
          return (
            <li key={run.id} className="row wrap">
              <span className="grow facts">
                <Tag tone={tone}>{label}</Tag>
                {reason && <span>{reason}</span>}
              </span>
              <span className="cap facts">
                {run.end && <span>用时 {duration(run.end.endedMs - run.startedMs)}</span>}
                <span>第 {run.taskRevision} 版</span>
                <Time ms={run.startedMs} />
              </span>
            </li>
          )
        })}
      </ul>
    </details>
  )
}

function DeleteTask({ task, onClose }: { task: TaskView; onClose: () => void }) {
  const { api } = useSpace()
  const { choose } = useNavigation()
  const { say } = useNotice()
  const remove = useMutation({
    mutationFn: () => api.deleteTask(task.id),
    onSuccess: () => say(`已删除任务 ${task.name}`),
  })
  const submit = () =>
    remove.mutate(undefined, {
      // 等待期间已经关掉对话框或去了别处时，不再改变那里的选择。
      onSuccess: () => {
        choose({ taskId: null })
        onClose()
      },
    })
  return (
    <Dialog
      title={`删除任务「${task.name}」？`}
      action="删除"
      danger
      busy={remove.isPending}
      onConfirm={submit}
      onClose={onClose}
    >
      <p>
        它的运行记录会一起删除。程序和项目文件不受影响，引用它的书签会保留，只是不再带着这个任务。
      </p>
      {remove.error && <Problem failure={remove.error} />}
    </Dialog>
  )
}
