import { useMutation } from '@tanstack/react-query'
import { useState } from 'react'
import { type ProjectPlace, useNavigation } from '../../app/navigation'
import { useNotice } from '../../app/notice'
import { useOverview, useSpace, useTasks } from '../../bridge/space'
import type { ProjectView, WorktreeView } from '../../bridge/types'
import { Loading } from '../../components/bits'
import { Dialog } from '../../components/Dialog'
import { shortOid } from '../../components/format'
import { Problem } from '../../components/Problem'
import {
  currentFile,
  currentMaterial,
  currentTab,
  currentTask,
  isHere,
} from '../projects/selection'
import { titleOf } from './title'

const LONGEST_NOTE = 500

interface Props {
  view: ProjectView
  tree: WorktreeView | null
  place: ProjectPlace
  onClose: () => void
}

/**
 * 保存正在查看的位置。只记录位置、版本和备注，不改动任何文件。
 *
 * 正在看的标签页里选中的资料或任务默认一起保存，包括页面自己选中的第一项。其他标签页里只算用户点选过
 * 的，除非要更新的书签本来就带着它。
 */
export function BookmarkDialog({ view, tree, place, onClose }: Props) {
  const { api } = useSpace()
  const { choose } = useNavigation()
  const { say } = useNotice()
  const existing = (useOverview().data?.bookmarks ?? []).filter(
    bookmark => bookmark.projectId === view.project.id,
  )
  const resumed = existing.find(bookmark => bookmark.id === place.bookmarkId)
  const [id, setId] = useState(resumed?.id ?? '')
  const [note, setNote] = useState(resumed?.note ?? '')
  const tab = currentTab(view, place)

  // 打开时就定下来。资料列表随后重新排序，也不会换成另一份。
  const [materialId] = useState(
    tab === 'materials' ? currentMaterial(view, tree, place)?.id : place.materialId,
  )
  const viewing = view.materials.find(material => material.id === materialId)
  const file = viewing ? currentFile(viewing, place) : null
  const [withMaterial, setWithMaterial] = useState(
    tab === 'materials' || resumed?.materialId === materialId,
  )
  const material = withMaterial ? viewing : undefined

  const board = useTasks(view.project.id)
  const tasks = board.data?.tasks ?? []
  const picked =
    tab === 'tasks'
      ? currentTask(tasks, view, tree, place)
      : tasks.find(task => task.id === place.taskId)
  // 书签只记一个目录，绑定在别处的任务不能一起保存。
  const running = picked && isHere(view, tree, picked) ? picked : undefined
  const [withTask, setWithTask] = useState(tab === 'tasks' || resumed?.taskId === place.taskId)
  const task = withTask ? running : undefined
  /** 读到任务之前，还说不清会保存什么。 */
  const unread = withTask && (tab === 'tasks' || place.taskId !== null) && !board.data

  const save = useMutation({
    mutationFn: () =>
      api.saveBookmark({
        id: id || null,
        projectId: view.project.id,
        worktreeId: tree?.id ?? null,
        materialId: material?.id ?? null,
        file: material ? file : null,
        taskId: task?.id ?? null,
        note,
      }),
    onSuccess: saved => say(`已保存 · ${titleOf(saved)}`),
  })
  const submit = () =>
    save.mutate(undefined, {
      // 等待期间已经关掉对话框或去了别处时，不再改变那里的选择。
      onSuccess: saved => {
        choose({ bookmarkId: saved.id })
        onClose()
      },
    })
  const commit = view.commits.find(commit => commit.oid === tree?.head)
  return (
    <Dialog
      title="保存位置"
      action="保存"
      busy={save.isPending}
      disabled={unread && !board.error}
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
          onChange={event => setNote(event.target.value)}
        />
      </label>
      <dl className="pairs">
        <dt>工作目录</dt>
        <dd>
          <code>{tree?.path ?? view.project.path}</code>
        </dd>
        {tree?.head && (
          <>
            <dt>版本</dt>
            <dd className="facts">
              <code>{commit?.short ?? shortOid(tree.head)}</code>
              <span>{commit?.subject}</span>
            </dd>
          </>
        )}
      </dl>
      {viewing && (
        <label className="check">
          <input
            type="checkbox"
            checked={withMaterial}
            onChange={event => setWithMaterial(event.target.checked)}
          />
          同时记住资料「{viewing.title ?? viewing.folder}」{file && `中的 ${file}`}
        </label>
      )}
      {running && (
        <label className="check">
          <input
            type="checkbox"
            checked={withTask}
            onChange={event => setWithTask(event.target.checked)}
          />
          同时记住任务「{running.name}」
        </label>
      )}
      {withTask && picked && !running && (
        <p className="cap">
          任务「{picked.name}」在另一个目录 <code>{picked.directory}</code>{' '}
          运行，不能和这个位置一起保存。
        </p>
      )}
      {unread &&
        (board.error ? (
          <Problem
            failure={{
              code: board.error.code,
              message: `任务暂时读不出来，现在保存就不会带上任务。${board.error.message}`,
            }}
            retry={() => void board.refetch()}
          />
        ) : (
          <Loading>正在读取任务…</Loading>
        ))}
      {existing.length > 0 && (
        <label className="field">
          保存为
          <select value={id} onChange={event => setId(event.target.value)}>
            <option value="">新的书签</option>
            {existing.map(bookmark => (
              <option key={bookmark.id} value={bookmark.id}>
                更新「{titleOf(bookmark)}」
              </option>
            ))}
          </select>
        </label>
      )}
      {save.error && <Problem failure={save.error} />}
    </Dialog>
  )
}
