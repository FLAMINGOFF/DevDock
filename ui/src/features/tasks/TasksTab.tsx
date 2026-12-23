import { useState } from 'react'
import { type ProjectPlace, useNavigation } from '../../app/navigation'
import { useTasks } from '../../bridge/space'
import type {
  BrokenSpec,
  ProjectView,
  TaskBoard,
  TaskDraft,
  TaskSpec,
  TaskSuggestion,
  TaskView,
  WorktreeView,
} from '../../bridge/types'
import { Button } from '../../components/Button'
import { Loading, Tag, Time } from '../../components/bits'
import { count } from '../../components/format'
import { Icon } from '../../components/Icon'
import { Problem } from '../../components/Problem'
import { currentTask, directoryId, isHere } from '../projects/selection'
import { BLANK } from './form'
import { endState, runState } from './labels'
import { TaskEditor } from './TaskEditor'
import { TaskSheet } from './TaskSheet'

interface Props {
  view: ProjectView
  tree: WorktreeView | null
  place: ProjectPlace
}

/** 任务与服务。新任务绑定正在查看的工作树，没有工作树时绑定项目目录。 */
export function TasksTab({ view, tree, place }: Props) {
  const board = useTasks(view.project.id)
  if (board.data) return <Board board={board.data} view={view} tree={tree} place={place} />
  if (!board.error) return <Loading />
  return <Problem failure={board.error} retry={() => void board.refetch()} />
}

interface Editing {
  draft: TaskDraft
  broken: BrokenSpec | null
}

function Board({ board, view, tree, place }: Props & { board: TaskBoard }) {
  const { tasks, suggestions, scripts } = board
  const [editing, setEditing] = useState<Editing | null>(null)
  /** 新任务绑定正在查看的工作树。 */
  const add = (name: string, spec: TaskSpec) => {
    const draft = { seen: null, projectId: view.project.id, worktreeId: tree?.id ?? null }
    setEditing({ draft: { ...draft, name, spec }, broken: null })
  }
  const edit = ({ id, revision, projectId, worktreeId, name, spec, broken }: TaskView) => {
    const draft = { seen: { id, revision }, projectId, worktreeId, name, spec: spec ?? BLANK }
    setEditing({ draft, broken })
  }
  const selected = currentTask(tasks, view, tree, place)
  return (
    <>
      <div className="line">
        <p className="cap">每次运行都由你核对后启动。DevDock 只停止自己启动的程序。</p>
        <Button icon="plus" onClick={() => add('', BLANK)}>
          新建任务
        </Button>
      </div>
      {selected ? (
        <div className="split">
          <div className="entries">
            {groups(tasks, view, tree).map(({ id, here, tasks }) => (
              <Group
                key={id ?? ''}
                directory={here ? null : (tasks[0]?.directory ?? null)}
                away={view.retained.some(tree => tree.id === id)}
                tasks={tasks}
                selected={selected.id}
              />
            ))}
          </div>
          <TaskSheet
            key={selected.id}
            task={selected}
            onEdit={() => edit(selected)}
            // 复制到正在查看的工作树，这样同一条命令可以在两处各运行一份。
            onCopy={() => selected.spec && add(selected.name, selected.spec)}
          />
        </div>
      ) : (
        <p className="empty">
          还没有任务。任务是一个程序加上它的参数，例如构建、测试，或者一个本地服务。
        </p>
      )}
      <Suggestions items={suggestions} onAdd={({ name, spec }) => add(name, spec)} />
      <Scripts names={scripts} />
      {editing && <TaskEditor view={view} {...editing} onClose={() => setEditing(null)} />}
    </>
  )
}

/** 按绑定的目录分组，正在查看的目录排在最前面。 */
function groups(tasks: TaskView[], view: ProjectView, tree: WorktreeView | null) {
  const groups = Map.groupBy(tasks, task => directoryId(view, task.worktreeId))
  return [...groups]
    .map(([id, tasks]) => ({ id, tasks, here: tasks.some(task => isHere(view, tree, task)) }))
    .sort((a, b) => Number(b.here) - Number(a.here))
}

function Group(props: {
  directory: string | null
  /** 这个目录在工作区之外，里面的任务暂时不能运行。 */
  away: boolean
  tasks: TaskView[]
  selected: string
}) {
  const { directory, away, tasks, selected } = props
  const { choose } = useNavigation()
  return (
    <section>
      {directory !== null && (
        <h3 className="cap facts">
          <span className="clip">在 {directory}</span>
          {away && <Tag tone="warn">在工作区之外</Tag>}
        </h3>
      )}
      {tasks.map(task => (
        <button
          key={task.id}
          type="button"
          className="entry"
          aria-pressed={task.id === selected}
          onClick={() => choose({ taskId: task.id })}
        >
          <Icon name={task.spec?.kind === 'service' ? 'terminal' : 'play'} />
          <span className="grow">
            <b>{task.name}</b>
            <span className="cap facts">
              <LastRun task={task} />
            </span>
          </span>
          <Icon name="arrow" />
        </button>
      ))}
    </section>
  )
}

function LastRun({ task }: { task: TaskView }) {
  const { run, history } = task
  if (run && run.phase !== 'ended') {
    const { label, tone } = runState(run)
    return (
      <>
        <Tag tone={tone}>{label}</Tag>
        {run.port !== null && <span>端口 {run.port}</span>}
      </>
    )
  }
  if (task.broken) return <Tag tone="warn">需要修复</Tag>
  const last = history[0]
  if (!last) return <span>还没有运行过</span>
  const { label, tone } = endState(last.end)
  return (
    <>
      <Tag tone={tone}>{label}</Tag>
      <Time ms={last.startedMs} />
    </>
  )
}

function Suggestions(props: { items: TaskSuggestion[]; onAdd: (item: TaskSuggestion) => void }) {
  const { items, onAdd } = props
  if (items.length === 0) return null
  return (
    <section>
      <h2>可以添加</h2>
      <ul className="rows">
        {items.map(item => (
          <li key={item.command} className="row">
            <div className="grow">
              <b>{item.name}</b>
              <div className="cap facts">
                <code>{item.command}</code>
                <span>依据 {item.evidence}</span>
              </div>
            </div>
            <Button icon="plus" onClick={() => onAdd(item)}>
              核对并添加
            </Button>
          </li>
        ))}
      </ul>
    </section>
  )
}

function Scripts({ names }: { names: string[] }) {
  if (names.length === 0) return null
  return (
    <details>
      <summary>
        <Icon name="arrow" />
        package.json 里有 {count(names.length)} 个脚本
      </summary>
      <div className="stack-tight inset">
        <p className="facts">
          {names.map(name => (
            <code key={name}>{name}</code>
          ))}
        </p>
        <p className="cap">
          脚本要经过命令行解释，DevDock 不直接运行。需要时请新建任务，写明实际的程序和参数。
        </p>
      </div>
    </details>
  )
}
