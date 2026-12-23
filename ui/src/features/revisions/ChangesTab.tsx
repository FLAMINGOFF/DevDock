import type { ProjectView, WorktreeView } from '../../bridge/types'
import { LocalChangesPanel } from './LocalChangesPanel'

export function ChangesTab({ view, tree }: { view: ProjectView; tree: WorktreeView | null }) {
  if (!tree) return <p className="empty">没有可以查看的工作树。</p>
  return <LocalChangesPanel view={view} tree={tree} />
}
