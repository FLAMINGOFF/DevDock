import { useState } from 'react'
import { type ProjectPlace, useNavigation } from '../../app/navigation'
import { useTasks } from '../../bridge/space'
import type {
  ProjectView,
  TaskBoard,
  TaskDraft,
  TaskSuggestion,
  TaskView,
  WorktreeView,
} from '../../bridge/types'
import { Button } from '../../components/Button'
import { Loading, Tag, Time } from '../../components/bits'
import { count } from '../../components/format'
import { Icon } from '../../components/Icon'
import { Problem } from '../../components/Problem'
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

function Board({ board, view, tree, place }: Props & { board: TaskBoard }) {
  const { tasks, suggestions, scripts } = board
  const [draft, setDraft] = useState<TaskDraft | null>(null)
  const here = tree?.path ?? view.project.path
  const blank: TaskDraft = {
    seen: null,
    projectId: view.project.id,
    worktreeId: tree?.id ?? null,
    name: '',
    spec: BLANK,
  }
  const selected =
    tasks.find(task => task.id === place.taskId) ??
    tasks.find(task => task.directory === here) ??
    tasks[0]
  return (
    <>
      <div className="line">
        <p className="cap">每次运行都由你核对后启动。DevDock 只停止自己启动的程序。</p>
        <Button icon="plus" onClick={() => setDraft(blank)}>
          新建任务
        </Button>
      </div>
      {selected ? (
        <div className="split">
          <div className="entries">
            {groups(tasks, here).map(([directory, tasks]) => (
              <Group
                key={directory}
                directory={directory === here ? null : directory}
                tasks={tasks}
                selected={selected.id}
              />
            ))}
          </div>
          <TaskSheet
            key={selected.id}
            task={selected}
            onEdit={() => {
              const { id, revision } = selected
              setDraft({ ...selected, seen: { id, revision } })
            }}
            // 复制到正在查看的工作树，这样同一条命令可以在两处各运行一份。
            onCopy={() => setDraft({ ...blank, name: selected.name, spec: selected.spec })}
          />
        </div>
      ) : (
        <p className="empty">
          还没有任务。任务是一个程序加上它的参数，例如构建、测试，或者一个本地服务。
        </p>
      )}
      <Suggestions
        items={suggestions}
        onAdd={({ name, spec }) => setDraft({ ...blank, name, spec })}
      />
      <Scripts names={scripts} />
      {draft && <TaskEditor view={view} draft={plain(draft)} onClose={() => setDraft(null)} />}
    </>
  )
}

/** 只留下命令需要的内容。 */
function plain({ seen, projectId, worktreeId, name, spec }: TaskDraft): TaskDraft {
  return { seen, projectId, worktreeId, name, spec }
}

/** 正在查看的目录排在最前面。 */
function groups(tasks: TaskView[], here: string): [string, TaskView[]][] {
  const groups = Object.entries(Object.groupBy(tasks, task => task.directory))
  return groups
    .map(([directory, tasks = []]): [string, TaskView[]] => [directory, tasks])
    .sort(([a], [b]) => Number(b === here) - Number(a === here))
}

function Group(props: { directory: string | null; tasks: TaskView[]; selected: string }) {
  const { directory, tasks, selected } = props
  const { choose } = useNavigation()
  return (
    <section>
      {directory !== null && (
        <h3 className="cap facts">
          <span className="clip">在 {directory}</span>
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
          <Icon name={task.spec.kind === 'service' ? 'terminal' : 'play'} />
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
  const last = history[0]
  if (!last) return <span>还没有运行过</span>
  const { label, tone } = endState(task.spec.kind, last.end)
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
