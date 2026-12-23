import { useNavigation } from '../../app/navigation'
import { useOpen } from '../../app/notice'
import { useWorktreeStatus } from '../../bridge/space'
import type {
  HeldWorktree,
  LocalSummary,
  OpenTarget,
  ProjectView,
  WorktreeView,
} from '../../bridge/types'
import { Button, IconButton } from '../../components/Button'
import { Tag, Time } from '../../components/bits'
import { count, shortOid } from '../../components/format'
import { Icon } from '../../components/Icon'

interface Props {
  view: ProjectView
  /** 打开、比较和保存都针对这一个工作树。 */
  selected: WorktreeView | null
}

export function Worktrees({ view, selected }: Props) {
  if (view.worktrees.length + view.held.length + view.outside.length === 0) return null
  return (
    <section className="trees" aria-label="工作树">
      {view.worktrees.map(tree => (
        <Row key={tree.id} view={view} tree={tree} selected={tree.id === selected?.id} />
      ))}
      {view.held.map(item => (
        <Held key={item.path} item={item} />
      ))}
      {view.outside.length > 0 && (
        <details className="outside">
          <summary>
            <Icon name="arrow" />
            <span className="cap">另有 {view.outside.length} 个工作树在工作区之外，只显示位置</span>
          </summary>
          <ul className="cap">
            {view.outside.map(path => (
              <li key={path}>
                <code>{path}</code>
              </li>
            ))}
          </ul>
          <p className="cap">
            把它们所在的目录添加为工作区后，才会读取内容。
            {view.retained.length > 0 && '绑定在那里的书签和任务都还保留着，添加之后可以接着用。'}
          </p>
        </details>
      )}
    </section>
  )
}

function Row(props: { view: ProjectView; tree: WorktreeView; selected: boolean }) {
  const { view, tree, selected } = props
  const { choose } = useNavigation()
  const open = useOpen()
  const commit = view.commits.find(commit => commit.oid === tree.head)
  const target: OpenTarget = {
    kind: 'worktree',
    projectId: view.project.id,
    worktreeId: tree.id,
    file: null,
  }
  return (
    <div className="tree">
      <button
        type="button"
        className="tree-main"
        aria-pressed={selected}
        onClick={() => choose({ worktreeId: tree.id })}
      >
        <Icon name="git" />
        <span className="grow">
          <span className="facts">
            <b>{tree.branch ?? '分离 HEAD'}</b>
            {tree.head ? (
              <code title={tree.head}>{commit?.short ?? shortOid(tree.head)}</code>
            ) : (
              <span className="warn">尚无提交</span>
            )}
            {view.worktrees.length > 1 && tree.main && <Tag>主工作树</Tag>}
            {commit && <span className="cap clip">{commit.subject}</span>}
          </span>
          <code className="cap">{tree.path}</code>
        </span>
        <Status view={view} tree={tree} />
      </button>
      {tree.presence !== 'missing' && (
        <>
          <IconButton
            label={`在文件管理器中打开 ${tree.path}`}
            icon="folder"
            onClick={() => open(target, 'reveal')}
          />
          <IconButton
            label={`用编辑器打开 ${tree.path}`}
            icon="code"
            onClick={() => open(target, 'edit')}
          />
        </>
      )}
    </div>
  )
}

/** 另一个项目还登记着这个目录。它有自己的任务和书签，由用户决定怎样处理。 */
function Held({ item }: { item: HeldWorktree }) {
  const { openProject } = useNavigation()
  return (
    <div className="tree held">
      <Icon name="warning" />
      <div className="grow">
        <code>{item.path}</code>
        <div className="cap">
          也是这个仓库的工作树，但还登记在「{item.project}」里。到那里处理之后，才会归到这个项目。
        </div>
      </div>
      <Button onClick={() => openProject(item.projectId)}>打开「{item.project}」</Button>
    </div>
  )
}

function Status({ view, tree }: { view: ProjectView; tree: WorktreeView }) {
  const status = useWorktreeStatus(view.project.id, tree)
  if (tree.presence === 'missing') return <Tag tone="warn">找不到目录</Tag>
  if (tree.presence === 'unknown') return <Tag tone="warn">暂时读不到</Tag>
  const { data, error } = status
  if (!data) return <span className="cap">{error ? error.message : '核对中…'}</span>
  return (
    <span className="tree-status">
      <Summary summary={data.summary} />
      {error && (
        <span className="cap" title={error.message}>
          核对失败，上次成功：
          <Time ms={data.checkedMs} />
        </span>
      )}
    </span>
  )
}

/** 同一个文件可以同时有暂存和未暂存的修改，所以各项之和可能大于文件数。 */
export function Summary({ summary }: { summary: LocalSummary }) {
  if (summary.files + summary.untrackedFolders === 0) {
    return (
      <Tag tone="yes">
        <Icon name="check" />
        无改动
      </Tag>
    )
  }
  return (
    <span className="facts">
      {summary.conflicted > 0 && <Tag tone="no">冲突 {count(summary.conflicted)}</Tag>}
      {summary.staged > 0 && <span>暂存 {count(summary.staged)}</span>}
      {summary.unstaged > 0 && <span>未暂存 {count(summary.unstaged)}</span>}
      {summary.untracked > 0 && <span>未跟踪 {count(summary.untracked)}</span>}
      {summary.untrackedFolders > 0 && (
        <span title="里面的文件没有逐个列出，数量不清楚">
          未跟踪目录 {count(summary.untrackedFolders)}
        </span>
      )}
    </span>
  )
}
