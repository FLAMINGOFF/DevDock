import { useMutation } from '@tanstack/react-query'
import { type ReactNode, useId, useState } from 'react'
import { type ProjectPlace, useNavigation } from '../../app/navigation'
import { useNotice } from '../../app/notice'
import { useOverview, useSpace, useTasks } from '../../bridge/space'
import type { ProjectView, WorktreeView } from '../../bridge/types'
import { Loading } from '../../components/bits'
import { Dialog } from '../../components/Dialog'
import { shortOid } from '../../components/format'
import { Problem } from '../../components/Problem'
import { currentMaterial, currentTab } from '../projects/selection'
import { currentHead, folderChoices, materialChoices, stays, taskChoices } from './keep'
import { titleOf } from './title'

const LONGEST_NOTE = 500

const CHANGED = {
  code: 'STALE',
  message: '这个书签或它用到的内容刚刚有变化。上面已经是现在的内容，请核对后再保存。',
} as const

interface Props {
  view: ProjectView
  tree: WorktreeView | null
  place: ProjectPlace
  onClose: () => void
}

/**
 * 保存正在查看的位置。只记录位置、版本和备注，不改动任何文件。
 *
 * 正在看的标签页里选中的资料或任务默认一起保存，包括页面自己选中的第一项。更新书签时先带上它原有的内容，
 * 规则见 keep.ts。
 */
export function BookmarkDialog({ view, tree, place, onClose }: Props) {
  const { api } = useSpace()
  const { choose } = useNavigation()
  const { say } = useNotice()
  const overview = useOverview()
  const existing = (overview.data?.bookmarks ?? []).filter(
    bookmark => bookmark.projectId === view.project.id,
  )
  const [id, setId] = useState(
    () => existing.find(bookmark => bookmark.id === place.bookmarkId)?.id ?? '',
  )
  const target = existing.find(bookmark => bookmark.id === id)
  /** 以下几项在用户动过之前都没有值，跟随要更新的书签。选择为空表示明确不要。 */
  const [written, write] = useState<string>()
  const [folderKey, chooseFolder] = useState<string | null>()
  const [materialKey, chooseMaterial] = useState<string | null>()
  const [taskKey, chooseTask] = useState<string | null>()
  const note = written ?? target?.note ?? ''
  const retarget = (next: string) => {
    setId(next)
    chooseFolder(undefined)
    chooseMaterial(undefined)
    chooseTask(undefined)
  }

  const folders = folderChoices(view, tree, place, target)
  const folder = folders.options.find(option => option.key === folderKey) ?? folders.usual
  const moved = target !== undefined && !stays(view, folder.tree, target)

  const tab = currentTab(view, place)
  // 打开时就定下来。资料列表随后重新排序，也不会换成另一份。
  const [openedId] = useState(
    tab === 'materials' ? currentMaterial(view, tree, place)?.id : place.materialId,
  )
  const materials = materialChoices(view, place, target, openedId)
  const material = chosenFrom(materials.options, materials.usual, materialKey)

  const board = useTasks(view.project.id)
  const tasks = taskChoices(view, tree, folder.tree, place, target, board.data?.tasks)
  const task = chosenFrom(tasks.options, tasks.usual, taskKey)
  // 读到任务之前，还说不清页面上显示的是哪一个，也说不清书签原有的那个是不是绑定在新的目录。
  const unread = !board.data && (tab === 'tasks' || (moved && target.taskId !== null))

  const save = useMutation({
    mutationFn: () =>
      api.saveBookmark(
        {
          id: target?.id ?? null,
          projectId: view.project.id,
          worktreeId: folder.tree?.id ?? null,
          materialId: material?.materialId ?? null,
          file: material?.file ?? null,
          taskId: task?.taskId ?? null,
          note,
        },
        target?.seen,
      ),
    onSuccess: saved => say(`已保存 · ${titleOf(saved)}`),
    onError: failure => {
      if (failure.code === 'STALE') void overview.refetch()
    },
  })
  const submit = () =>
    save.mutate(undefined, {
      // 等待期间已经关掉对话框或去了别处时，不再改变那里的选择。
      onSuccess: saved => {
        choose({ bookmarkId: saved.id })
        onClose()
      },
    })
  const current = currentHead(view, folder.tree)
  const head = current === undefined && !moved ? target?.head : current
  const commit = view.commits.find(commit => commit.oid === head)
  return (
    <Dialog
      title="保存位置"
      action="保存"
      busy={save.isPending}
      // 更新要以现在的书签为准，正在重新读取时先等一下。
      disabled={(target && overview.isFetching) || (unread && !board.error)}
      onConfirm={submit}
      onClose={onClose}
    >
      <label className="field">
        下一步
        <textarea
          data-focus
          rows={3}
          maxLength={LONGEST_NOTE}
          placeholder="例如：核对重启后的健康检查结果"
          value={note}
          onChange={event => write(event.target.value)}
        />
      </label>
      <dl className="pairs">
        <dt>工作目录</dt>
        <dd>
          {folders.options.length === 1 ? (
            <code>{folder.name}</code>
          ) : (
            <OneOf
              legend="记住哪个目录"
              options={folders.options}
              chosen={folder}
              show={path => <code>{path}</code>}
              onChoose={chooseFolder}
            />
          )}
        </dd>
        {head && (
          <>
            <dt>版本</dt>
            <dd className="facts">
              <code>{commit?.short ?? shortOid(head)}</code>
              <span>{commit?.subject}</span>
            </dd>
          </>
        )}
      </dl>
      {folders.options.length > 1 && !moved && current === undefined && (
        <p className="cap">现在打不开这个目录，更新之后仍然保留书签原来的目录和版本。</p>
      )}
      <Keep what="资料" options={materials.options} chosen={material} onChoose={chooseMaterial} />
      <Keep what="任务" options={tasks.options} chosen={task} onChoose={chooseTask} />
      {tasks.elsewhere.map(({ id, name, directory }) => (
        <p key={id} className="cap">
          任务「{name}」在另一个目录 <code>{directory}</code> 运行，不能和这个位置一起保存。
          {id === target?.taskId && '更新之后，书签不再带着它。'}
        </p>
      ))}
      {unread &&
        (board.error ? (
          <Problem
            failure={{
              code: board.error.code,
              message: `任务暂时读不出来，现在保存${
                target?.taskId ? `只会保留书签里原来的「${target.task}」` : '就不会带上任务'
              }。${board.error.message}`,
            }}
            retry={() => void board.refetch()}
          />
        ) : (
          <Loading>正在读取任务…</Loading>
        ))}
      {existing.length > 0 && (
        <label className="field">
          保存为
          <select value={target?.id ?? ''} onChange={event => retarget(event.target.value)}>
            <option value="">新的书签</option>
            {existing.map(bookmark => (
              <option key={bookmark.id} value={bookmark.id}>
                更新「{titleOf(bookmark)}」
              </option>
            ))}
          </select>
        </label>
      )}
      {save.error && <Problem failure={save.error.code === 'STALE' ? CHANGED : save.error} />}
    </Dialog>
  )
}

interface Option {
  key: string
  name: string
}

/** 没有动过，或者选过的那一个已经不在候选里，就用默认的。 */
function chosenFrom<T extends Option>(
  options: T[],
  usual: T | undefined,
  key: string | null | undefined,
): T | undefined {
  return key === null ? undefined : (options.find(option => option.key === key) ?? usual)
}

/** 要不要一起记住。只有一个时勾选，页面上的和书签原有的不同时选其中一个，也可以都不带。 */
function Keep(props: {
  what: string
  options: Option[]
  chosen: Option | undefined
  onChoose: (key: string | null) => void
}) {
  const { what, options, chosen, onChoose } = props
  const [only, original] = options
  if (!only) return null
  if (original) {
    return (
      <OneOf
        legend={`同时记住哪一个${what}`}
        options={options}
        chosen={chosen}
        show={name => `同时记住${name}`}
        none={`不带${what}`}
        onChoose={onChoose}
      />
    )
  }
  return (
    <label className="check">
      <input
        type="checkbox"
        checked={chosen !== undefined}
        onChange={event => onChoose(event.target.checked ? only.key : null)}
      />
      同时记住{only.name}
    </label>
  )
}

/** 在页面上的和书签原有的之间选一个，后者排在后面。`none` 是都不要时的说法，没有就必须选一个。 */
function OneOf(props: {
  legend: string
  options: Option[]
  chosen: Option | undefined
  show: (name: string) => ReactNode
  none?: string
  onChoose: (key: string | null) => void
}) {
  const { legend, options, chosen, show, none, onChoose } = props
  const group = useId()
  return (
    <fieldset className="stack-tight">
      <legend className="hidden">{legend}</legend>
      {options.map((option, index) => (
        <label key={option.key} className="check">
          <input
            type="radio"
            name={group}
            checked={option.key === chosen?.key}
            onChange={() => onChoose(option.key)}
          />
          <span>
            {show(option.name)}
            {index > 0 && '（书签里原来的）'}
          </span>
        </label>
      ))}
      {none && (
        <label className="check">
          <input
            type="radio"
            name={group}
            checked={chosen === undefined}
            onChange={() => onChoose(null)}
          />
          {none}
        </label>
      )}
    </fieldset>
  )
}
