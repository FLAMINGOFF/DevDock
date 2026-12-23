import { useMutation, useQuery } from '@tanstack/react-query'
import { useState } from 'react'
import { useNavigation } from '../../app/navigation'
import { useNotice } from '../../app/notice'
import { useSpace } from '../../bridge/space'
import type { Fingerprint, RemovalPreview, RootView } from '../../bridge/types'
import { Dialog } from '../../components/Dialog'
import { count } from '../../components/format'
import { Problem } from '../../components/Problem'

const CHANGED = {
  code: 'STALE',
  message: '打开这个窗口之后，会删除的记录有变化。上面是现在的数量，请重新核对。',
} as const

/**
 * 移除之前列出会一并删除的记录。磁盘上的文件不受影响。
 *
 * 只能按眼前的清单移除：记录有变化时先重新读取，读完之前不能确认。来不及读到的变化由 Rust 端
 * 在删除之前核对。
 */
export function RemoveRoot({ root, onClose }: { root: RootView; onClose: () => void }) {
  const { space, api } = useSpace()
  const { go } = useNavigation()
  const { say } = useNotice()
  const usage = useQuery({
    queryKey: [space, 'usage', root.id],
    queryFn: () => api.rootUsage(root.id),
    gcTime: 0,
  })
  const listed = usage.data
  // 内容相同的结果会沿用原来的对象，所以换了对象就是清单变了。
  const [first, setFirst] = useState<RemovalPreview>()
  if (listed && !first) setFirst(listed)
  const remove = useMutation({
    mutationFn: (seen: Fingerprint) => api.removeRoot(root.id, seen),
    onSuccess: () => say(`已移除工作区 ${root.path}`),
    onError: failure => {
      if (failure.code === 'STALE') void usage.refetch()
    },
  })
  const submit = () => {
    if (!listed) return
    remove.mutate(listed.seen, {
      // 等待期间已经关掉对话框或去了别处时，留在那里。
      onSuccess: () => {
        go({ page: 'home' })
        onClose()
      },
    })
  }
  // 移除的途中和之后，清单自然会变，也会读不到。
  const settled = remove.isPending || remove.isSuccess
  const refused = remove.error?.code === 'STALE'
  const changed = refused || listed !== first
  return (
    <Dialog
      title="移除工作区"
      action="移除"
      danger
      busy={remove.isPending}
      disabled={!listed || usage.isFetching || usage.isError}
      onConfirm={submit}
      onClose={onClose}
    >
      <p>
        <code>{root.path}</code>
      </p>
      {listed && (
        <p>
          DevDock 会删除与它有关的记录：{count(listed.projects)} 个项目、
          {count(listed.tasks)} 个任务、{count(listed.bookmarks)} 个书签、
          {count(listed.reviews)} 条确认、忽略或手工添加过的资料关联
          {listed.tasks > 0 && '，以及任务的运行记录'}。这些记录不能恢复。
        </p>
      )}
      {listed && listed.detachedBookmarks > 0 && (
        <p>
          其他工作区还有 {count(listed.detachedBookmarks)}{' '}
          个书签用到这里的资料。书签会保留，但不再记得是哪份资料和哪个文件。
        </p>
      )}
      <p className="cap">磁盘上的文件不会改动。</p>
      {!settled && usage.error && (
        <Problem failure={usage.error} retry={() => void usage.refetch()} />
      )}
      {!settled && !usage.error && changed && <Problem failure={CHANGED} />}
      {remove.error && !refused && <Problem failure={remove.error} />}
    </Dialog>
  )
}
