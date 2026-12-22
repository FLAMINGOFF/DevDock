import { keepPreviousData, useMutation, useQuery } from '@tanstack/react-query'
import { type ReactNode, useEffect, useState } from 'react'
import { useNotice } from '../../app/notice'
import { useSpace } from '../../bridge/space'
import type {
  Blocker,
  Occupant,
  PlanId,
  Ready,
  RunPreview,
  TaskSpec,
  TaskView,
} from '../../bridge/types'
import { Button } from '../../components/Button'
import { Loading, Time } from '../../components/bits'
import { Dialog } from '../../components/Dialog'
import { count } from '../../components/format'
import { Icon } from '../../components/Icon'
import { Problem } from '../../components/Problem'

interface Props {
  task: TaskView
  spec: TaskSpec
  onEdit: () => void
  onClose: () => void
}

/**
 * 启动之前核对确切的命令和目录。
 *
 * 每次打开都重新解析。确认只对显示的内容有效，之后有变化会要求重新核对。
 */
export function RunDialog({ task, spec, onEdit, onClose }: Props) {
  const { space, api } = useSpace()
  const { say } = useNotice()
  // 只为这一次换的端口，不改动任务。
  const [port, setPort] = useState<number | null>(null)
  // 输入框里的文字，没有改过时显示预览里的端口。
  const [typed, setTyped] = useState<string | null>(null)
  const plan = useQuery({
    queryKey: [space, 'plan', task.id, task.revision, port],
    queryFn: () => api.prepareRun(task.id, port),
    placeholderData: keepPreviousData,
    refetchOnMount: 'always',
    gcTime: 0,
  })
  const start = useMutation({
    mutationFn: (planId: PlanId) => api.startRun(planId),
    onSuccess: run => say(`${run.name} 已启动`),
    // 预览已经用过或失效，取一份新的给用户核对。
    onError: () => void plan.refetch(),
  })
  const { data } = plan
  const again = () => {
    start.reset()
    void plan.refetch()
  }
  const planId = data?.planId
  const typing = typed !== null && typed !== String(data?.port?.number)
  const { program } = spec
  const verb = spec.kind === 'service' ? '启动' : '运行'
  return (
    <Dialog
      title={`${verb}「${task.name}」？`}
      action={verb}
      busy={start.isPending}
      disabled={!planId || typing || plan.isFetching}
      onConfirm={() => planId && start.mutate(planId, { onSuccess: onClose })}
      onClose={onClose}
    >
      {!data && !plan.error && <Loading>正在核对…</Loading>}
      {plan.error && <Problem failure={plan.error} retry={again} />}
      {data && !plan.error && (
        <>
          {data.blocker ? (
            <Blocked
              blocker={data.blocker}
              onPort={port => {
                setTyped(null)
                setPort(port)
              }}
              onEdit={onEdit}
              onAgain={again}
              checking={plan.isFetching}
            />
          ) : (
            start.error && <Problem failure={start.error} />
          )}
          <pre className="command">{data.command}</pre>
          <dl className="pairs">
            <dt>目录</dt>
            <dd>
              <code>{data.cwd}</code>
            </dd>
          </dl>
          {data.port?.adjustable && (
            <PortField
              text={typed ?? String(data.port.number)}
              changed={typing}
              onType={setTyped}
              onChange={setPort}
            />
          )}
          <Details
            preview={data}
            tool={program.origin === 'tool' ? program.name : null}
            onTool={again}
          />
          <p className="cap">
            程序以你的用户权限运行，DevDock 不能限制它读写哪些文件。只运行你信任的代码。
          </p>
        </>
      )}
    </Dialog>
  )
}

/** 输入停下来之后才重新核对。在那之前不能启动，免得用的还是旧端口。 */
function PortField(props: {
  text: string
  /** 和预览里的端口不同。 */
  changed: boolean
  onType: (text: string) => void
  onChange: (port: number) => void
}) {
  const { text, changed, onType, onChange } = props
  const wanted = Number(text)
  const valid = Number.isInteger(wanted) && wanted >= 1 && wanted <= 65535
  useEffect(() => {
    if (!changed || !valid) return
    const timer = setTimeout(() => onChange(wanted), 400)
    return () => clearTimeout(timer)
  }, [changed, valid, wanted, onChange])
  return (
    <label className="field">
      端口
      <input
        inputMode="numeric"
        value={text}
        aria-invalid={!valid}
        onChange={event => onType(event.target.value.trim())}
      />
      <span className="cap">
        {valid ? '在这里换端口只对这一次有效。' : '端口需要在 1 到 65535 之间。'}
      </span>
    </label>
  )
}

/** 第一次运行，或内容和上次不同时展开。`tool` 是本机工具的名称，可以改用另一个程序。 */
function Details(props: { preview: RunPreview; tool: string | null; onTool: () => void }) {
  const { preview, tool, onTool } = props
  const { program, args, port, ready, environment, familiar } = preview
  return (
    <details open={!familiar}>
      <summary>
        <Icon name="arrow" />
        <b>完整内容</b>
        {familiar && <span className="cap">和上次启动时相同</span>}
      </summary>
      <dl className="pairs">
        {program && (
          <>
            <dt>程序</dt>
            <dd>
              <code>{program.path}</code>
              {program.modifiedMs !== null && (
                <span className="cap">
                  {' '}
                  文件修改于 <Time ms={program.modifiedMs} />
                </span>
              )}
              {tool !== null && <OtherTool name={tool} onDone={onTool} />}
            </dd>
          </>
        )}
        <dt>参数</dt>
        <dd>
          {args.length === 0 ? (
            '没有'
          ) : (
            <ol className="args">
              {args.map((arg, index) => (
                <li key={index}>
                  <code>{arg}</code>
                </li>
              ))}
            </ol>
          )}
        </dd>
        {ready && port && (
          <>
            <dt>就绪检查</dt>
            <dd>
              <code>{readyRule(ready, port.number)}</code>
            </dd>
          </>
        )}
        <dt>环境变量</dt>
        <dd>
          <details>
            <summary>
              <Icon name="arrow" />
              继承 DevDock 的 {count(environment.length)} 个变量
            </summary>
            <p className="cap">{environment.join('、')}</p>
          </details>
        </dd>
      </dl>
    </details>
  )
}

/** 只向本机发送。服务监听 IPv4 还是 IPv6，要等它启动之后才知道。 */
function readyRule(ready: Ready, port: number): string {
  const fields = Object.entries(ready.jsonEquals ?? {}).map(
    ([field, value]) => `${field} = ${JSON.stringify(value)}`,
  )
  const expected = [String(ready.status), ...fields].join('，')
  return `GET http://localhost:${port}${ready.path} → ${expected}`
}

/** 暂时不能启动的原因和下一步。 */
function Blocked(props: {
  blocker: Blocker
  checking: boolean
  onPort: (port: number) => void
  onEdit: () => void
  onAgain: () => void
}) {
  const { blocker, checking, onPort, onEdit, onAgain } = props
  const again = (
    <Button icon="refresh" busy={checking} onClick={onAgain}>
      重新检查
    </Button>
  )
  switch (blocker.kind) {
    case 'running':
      return <Reason text="这个任务已经在运行。要重新启动，请先停止它。" />
    case 'notBuilt':
      return (
        <Reason text={`任务目录里没有 ${blocker.path}。请先构建，DevDock 不会代为构建或安装依赖。`}>
          {again}
        </Reason>
      )
    case 'unknownTool':
      return <UnknownTool name={blocker.name} found={blocker.found} onAgain={onAgain} />
    case 'portBusy': {
      const { port, occupant, suggestion } = blocker
      const text = `端口 ${port} ${occupied(occupant)}，任务没有启动。`
      return (
        <Reason text={suggestion === null ? `${text}请编辑任务，换一个端口。` : text}>
          {suggestion === null ? (
            <Button icon="edit" onClick={onEdit}>
              编辑任务
            </Button>
          ) : (
            <Button kind="primary" onClick={() => onPort(suggestion)}>
              改用 {suggestion}
            </Button>
          )}
          {again}
        </Reason>
      )
    }
  }
}

function occupied(occupant: Occupant): string {
  switch (occupant.by) {
    case 'task':
      return `正由任务「${occupant.name}」使用`
    case 'program':
      return occupant.name === null
        ? '已被其他程序占用'
        : `已被其他程序 ${occupant.name} 占用，DevDock 不会结束它`
    case 'system':
      return '由系统保留，普通程序不能使用'
  }
}

/** 确认本机工具的位置，由用户另选，或使用找到的那个。之后同名的任务都用它。 */
function useConfirmTool(name: string, onDone: () => void) {
  const { api } = useSpace()
  return useMutation({
    mutationFn: async (pick: boolean) => {
      await (pick ? api.pickTool(name) : api.useFoundTool(name))
    },
    onSuccess: onDone,
  })
}

/** 之前确认的程序不合适，例如装了新版本。 */
function OtherTool({ name, onDone }: { name: string; onDone: () => void }) {
  const confirm = useConfirmTool(name, onDone)
  return (
    <>
      <div>
        <Button busy={confirm.isPending} onClick={() => confirm.mutate(true)}>
          改用其他程序…
        </Button>
      </div>
      {confirm.error && <Problem failure={confirm.error} />}
    </>
  )
}

function UnknownTool(props: { name: string; found: string | null; onAgain: () => void }) {
  const { name, found, onAgain } = props
  const confirm = useConfirmTool(name, onAgain)
  return (
    <>
      <Reason
        text={
          found === null
            ? `没有在 PATH 里找到 ${name}。请指出它的位置。`
            : `第一次使用 ${name}，请确认它的位置：${found}`
        }
      >
        {found !== null && (
          <Button kind="primary" busy={confirm.isPending} onClick={() => confirm.mutate(false)}>
            使用这个位置
          </Button>
        )}
        <Button busy={confirm.isPending} onClick={() => confirm.mutate(true)}>
          选择程序…
        </Button>
      </Reason>
      {confirm.error && <Problem failure={confirm.error} />}
    </>
  )
}

function Reason({ text, children }: { text: string; children?: ReactNode }) {
  return (
    <div className="problem" role="alert">
      <Icon name="warning" />
      <p>{text}</p>
      {children && <div className="bar">{children}</div>}
    </div>
  )
}
