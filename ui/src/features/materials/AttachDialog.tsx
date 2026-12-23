import { useMutation } from '@tanstack/react-query'
import { useState } from 'react'
import { useNavigation } from '../../app/navigation'
import { useNotice } from '../../app/notice'
import { useSpace } from '../../bridge/space'
import type { CommitInfo, Place, ProjectView, WorktreeView } from '../../bridge/types'
import { Dialog } from '../../components/Dialog'
import { baseName } from '../../components/format'
import { Problem } from '../../components/Problem'
import { RevisionPicker } from '../revisions/RevisionPicker'

interface Props {
  view: ProjectView
  tree: WorktreeView | null
  place: Place
  onClose: () => void
}

export function AttachDialog({ view, tree, place, onClose }: Props) {
  const { api } = useSpace()
  const { choose } = useNavigation()
  const { say } = useNotice()
  const [commit, setCommit] = useState<CommitInfo | null>(null)
  const attach = useMutation({
    mutationFn: () => api.attachMaterial(view.project.id, place, commit?.oid ?? null),
    onSuccess: () => say(`已添加资料 ${baseName(place.path)}`),
  })
  const submit = () =>
    attach.mutate(undefined, {
      // 等待期间已经关掉对话框或去了别处时，不再改变那里的选择。
      onSuccess: materialId => {
        choose({ tab: 'materials', filter: 'all', materialId, file: null })
        onClose()
      },
    })
  return (
    <Dialog
      title="添加资料"
      action={commit ? `关联到 ${commit.short}` : '先添加，以后再选版本'}
      busy={attach.isPending}
      onConfirm={submit}
      onClose={onClose}
    >
      <p>
        <code>{place.path}</code>
      </p>
      <RevisionPicker view={view} tree={tree} value={commit} onChange={setCommit} />
      {attach.error && <Problem failure={attach.error} />}
    </Dialog>
  )
}
