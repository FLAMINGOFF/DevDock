import { useMutation, useQuery } from '@tanstack/react-query'
import { useNavigation } from '../../app/navigation'
import { useNotice } from '../../app/notice'
import { useSpace } from '../../bridge/space'
import type { RootView } from '../../bridge/types'
import { Dialog } from '../../components/Dialog'
import { count } from '../../components/format'
import { Problem } from '../../components/Problem'

/** 移除之前列出会一并删除的记录。磁盘上的文件不受影响。 */
export function RemoveRoot({ root, onClose }: { root: RootView; onClose: () => void }) {
  const { space, api } = useSpace()
  const { go } = useNavigation()
  const { say } = useNotice()
  const usage = useQuery({
    queryKey: [space, 'usage', root.id],
    queryFn: () => api.rootUsage(root.id),
    gcTime: 0,
  })
  const remove = useMutation({
    mutationFn: () => api.removeRoot(root.id),
    onSuccess: () => say(`已移除工作区 ${root.path}`),
  })
  const submit = () =>
    remove.mutate(undefined, {
      // 等待期间已经关掉对话框或去了别处时，留在那里。
      onSuccess: () => {
        go({ page: 'home' })
        onClose()
      },
    })
  const failure = usage.error ?? remove.error
  return (
    <Dialog
      title="移除工作区"
      action="移除"
      danger
      busy={remove.isPending}
      disabled={!usage.data}
      onConfirm={submit}
      onClose={onClose}
    >
      <p>
        <code>{root.path}</code>
      </p>
      {usage.data && (
        <p>
          DevDock 会删除与它有关的记录：{count(usage.data.projects)} 个项目、
          {count(usage.data.tasks)} 个任务、{count(usage.data.bookmarks)} 个书签、
          {count(usage.data.reviews)} 条确认、忽略或手工添加过的资料关联。这些记录不能恢复。
        </p>
      )}
      {usage.data && usage.data.detachedBookmarks > 0 && (
        <p>
          其他工作区还有 {count(usage.data.detachedBookmarks)}{' '}
          个书签用到这里的资料。书签会保留，但不再记得是哪份资料和哪个文件。
        </p>
      )}
      <p className="cap">磁盘上的文件不会改动。</p>
      {failure && <Problem failure={failure} />}
    </Dialog>
  )
}
