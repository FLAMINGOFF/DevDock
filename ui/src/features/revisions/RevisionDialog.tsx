import { useQuery } from '@tanstack/react-query'
import { useState } from 'react'
import type { Failure } from '../../bridge/errors'
import { useSpace } from '../../bridge/space'
import type { CommitInfo, Oid, ProjectView, WorktreeView } from '../../bridge/types'
import { Lines } from '../../components/bits'
import { Dialog } from '../../components/Dialog'
import { count } from '../../components/format'
import { Problem } from '../../components/Problem'
import { RevisionPicker } from './RevisionPicker'

interface Props {
  title: string
  view: ProjectView
  tree: WorktreeView | null
  /** 原来的版本。选好新的之后显示两者相差多少。 */
  previous?: Oid | null
  busy?: boolean
  failure?: Failure | null
  onPick: (commit: CommitInfo) => void
  onClose: () => void
}

export function RevisionDialog(props: Props) {
  const { title, view, tree, previous, busy, failure, onPick, onClose } = props
  const [commit, setCommit] = useState<CommitInfo | null>(null)
  return (
    <Dialog
      title={title}
      action={commit ? `使用 ${commit.short}` : '使用这个版本'}
      busy={busy}
      disabled={!commit || commit.oid === previous}
      onConfirm={() => commit && onPick(commit)}
      onClose={onClose}
    >
      <RevisionPicker view={view} tree={tree} value={commit} onChange={setCommit} />
      {previous && commit && (
        <Difference projectId={view.project.id} from={previous} to={commit.oid} />
      )}
      {failure && <Problem failure={failure} />}
    </Dialog>
  )
}

function Difference({ projectId, from, to }: { projectId: string; from: Oid; to: Oid }) {
  const { space, api } = useSpace()
  const { data } = useQuery({
    queryKey: [space, 'project', projectId, 'difference', from, to],
    queryFn: () =>
      api.compareRevisions(
        projectId,
        { kind: 'commit', oid: from },
        { kind: 'commit', oid: to },
        0,
      ),
    enabled: from !== to,
  })
  if (from === to) return <p className="note">这就是现在关联的版本。</p>
  if (!data) return null
  return (
    <p className="note facts">
      <span>
        与原来的 {data.from.short} 相差 {count(data.totals.files)} 个文件
      </span>
      <Lines lines={data.totals} />
    </p>
  )
}
