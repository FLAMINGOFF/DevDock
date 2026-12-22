import { useMutation } from '@tanstack/react-query'
import { useState } from 'react'
import { type ProjectPlace, useNavigation } from '../../app/navigation'
import { useNotice } from '../../app/notice'
import { useOverview, useSpace, useTasks } from '../../bridge/space'
import type { ProjectView, WorktreeView } from '../../bridge/types'
import { Dialog } from '../../components/Dialog'
import { shortOid } from '../../components/format'
import { Problem } from '../../components/Problem'
import { titleOf } from './title'

const LONGEST_NOTE = 500

interface Props {
  view: ProjectView
  tree: WorktreeView | null
  place: ProjectPlace
  onClose: () => void
}

/** 保存正在查看的位置。只记录位置、版本和备注，不改动任何文件。 */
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
  const viewing = view.materials.find(material => material.id === place.materialId)
  const [withMaterial, setWithMaterial] = useState(place.tab === 'materials')
  const material = withMaterial ? viewing : undefined
  const directory = tree?.path ?? view.project.path
  // 书签只记一个目录，绑定在别处的任务不能一起保存。
  const running = useTasks(view.project.id).data?.tasks.find(
    task => task.id === place.taskId && task.directory === directory,
  )
  const [withTask, setWithTask] = useState(place.tab === 'tasks')
  const task = withTask ? running : undefined

  const save = useMutation({
    mutationFn: () =>
      api.saveBookmark({
        id: id || null,
        projectId: view.project.id,
        worktreeId: tree?.id ?? null,
        materialId: material?.id ?? null,
        file: material ? place.file : null,
        taskId: task?.id ?? null,
        note,
      }),
    onSuccess: saved => {
      say(`已保存 · ${titleOf(saved)}`)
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
      onConfirm={() => save.mutate()}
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
          <code>{directory}</code>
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
          同时记住资料「{viewing.title ?? viewing.folder}」{place.file && `中的 ${place.file}`}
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
