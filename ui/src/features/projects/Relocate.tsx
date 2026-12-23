import { useMutation } from '@tanstack/react-query'
import { useState } from 'react'
import { useNotice } from '../../app/notice'
import { useSpace } from '../../bridge/space'
import type { ProjectView, RelocationPreview } from '../../bridge/types'
import { Button } from '../../components/Button'
import { Dialog } from '../../components/Dialog'
import { Problem } from '../../components/Problem'

/** 目录不在原处。先核对用户指定的新位置，确认后才改绑。 */
export function Relocate({ view }: { view: ProjectView }) {
  const { api } = useSpace()
  const { project } = view
  const [preview, setPreview] = useState<RelocationPreview | null>(null)
  const pick = useMutation({
    mutationFn: async () => {
      const place = await api.pickPlace(`选择 ${project.name} 现在的位置`)
      return place && api.previewRelocation(project.id, place)
    },
    onSuccess: setPreview,
  })
  return (
    <section className="sheet">
      <h2>找不到这个项目的目录</h2>
      <p>
        <code>{project.path}</code>{' '}
        不在原处。如果只是移动或改名了，请指出新的位置。书签、确认过的资料和设置都会保留。
      </p>
      <div className="bar">
        <Button kind="primary" busy={pick.isPending} onClick={() => pick.mutate()}>
          选择新位置…
        </Button>
      </div>
      {pick.error && <Problem failure={pick.error} />}
      {preview && <ConfirmMove preview={preview} onClose={() => setPreview(null)} />}
    </section>
  )
}

const CHANGED = {
  code: 'STALE',
  message: '刚才核对的情况有变化。上面是重新核对的结果，请再看一遍。',
} as const

/** 只按眼前的核对结果改绑。情况变过时重新核对，由用户再确认一次。 */
function ConfirmMove(props: { preview: RelocationPreview; onClose: () => void }) {
  const { onClose } = props
  const { api } = useSpace()
  const { say } = useNotice()
  const [preview, setPreview] = useState(props.preview)
  const again = useMutation({
    mutationFn: () => api.previewRelocation(preview.projectId, preview.place),
    onSuccess: setPreview,
  })
  const move = useMutation({
    mutationFn: () => api.relocateProject(preview),
    onSuccess: () => say(`已改到 ${preview.place.path}`),
    onError: failure => {
      if (failure.code === 'STALE') again.mutate()
    },
  })
  const refused = move.error?.code === 'STALE'
  const { commits } = preview
  return (
    <Dialog
      title="改用这个位置？"
      action="改用新位置"
      busy={move.isPending}
      disabled={again.isPending || again.isError}
      onConfirm={() => move.mutate(undefined, { onSuccess: onClose })}
      onClose={onClose}
    >
      <dl className="pairs">
        <dt>原来</dt>
        <dd>
          <code>{preview.oldPath}</code>
        </dd>
        <dt>现在</dt>
        <dd>
          <code>{preview.place.path}</code>
        </dd>
      </dl>
      <ul className="facts-list">
        {commits && (
          <li>
            记录过的 {commits.total} 个提交，在新位置找到 {commits.known} 个。
          </li>
        )}
        {!preview.sameName && <li className="warn">目录名和原来不同，请确认是同一个项目。</li>}
        {preview.materials > 0 && <li>旁边 {preview.materials} 份资料会一起改到新位置。</li>}
        {preview.merges && (
          <li className="warn">
            新位置已经登记为「{preview.merges}」，确认后两者合并，保留这个项目的设置。
          </li>
        )}
      </ul>
      {again.error && <Problem failure={again.error} retry={() => again.mutate()} />}
      {refused && !again.error && <Problem failure={CHANGED} />}
      {move.error && !refused && <Problem failure={move.error} />}
    </Dialog>
  )
}
