import { useRef } from 'react'
import { useNavigation } from '../../app/navigation'
import type { Overview, ProjectCard, ProjectId } from '../../bridge/types'
import { IconButton } from '../../components/Button'
import { Time } from '../../components/bits'
import { baseName } from '../../components/format'
import { Icon } from '../../components/Icon'
import { useAddRoot } from './scans'

export function Rail({ overview }: { overview: Overview }) {
  const { view, go, openProject } = useNavigation()
  const add = useAddRoot()
  const projects = useSteadyOrder(overview.projects.filter(project => !project.hidden))
  return (
    <nav className="rail" aria-label="项目与书签">
      <div className="label line">
        项目
        <IconButton
          label="添加工作区"
          icon="plus"
          disabled={add.isPending}
          onClick={() => add.mutate()}
        />
      </div>
      {projects.map(project => (
        <button
          key={project.id}
          type="button"
          className="rail-item"
          title={project.path}
          aria-current={view.page === 'project' && view.projectId === project.id}
          onClick={() => openProject(project.id)}
        >
          <Icon name={projectIcon(project)} />
          <span className="grow">{project.name}</span>
          {project.pinned && <Icon name="pin" />}
        </button>
      ))}
      <div className="rail-group">
        <div className="label">续做书签</div>
        {overview.bookmarks.length === 0 && (
          <p className="cap rail-note">保存正在查看的位置，下次从这里继续。</p>
        )}
        {overview.bookmarks.map(bookmark => (
          <button
            key={bookmark.id}
            type="button"
            className="rail-item"
            aria-current={view.page === 'resume' && view.bookmarkId === bookmark.id}
            onClick={() => go({ page: 'resume', bookmarkId: bookmark.id })}
          >
            <Icon name="bookmark" />
            <span className="grow">
              <span className="clip">{bookmark.note || bookmark.material || '没有写下一步'}</span>
              <span className="cap">
                {overview.projects.find(project => project.id === bookmark.projectId)?.name} ·{' '}
                <Time ms={bookmark.savedMs} />
              </span>
            </span>
          </button>
        ))}
      </div>
      <div className="rail-group">
        <div className="label">工作区</div>
        {overview.roots.map(root => (
          <button
            key={root.id}
            type="button"
            className="rail-item"
            title={root.path}
            aria-current={view.page === 'scan' && view.rootId === root.id}
            onClick={() => go({ page: 'scan', rootId: root.id })}
          >
            <Icon name="search" />
            <span className="grow">{baseName(root.path)}</span>
            {root.scanning && <span className="cap">扫描中</span>}
          </button>
        ))}
      </div>
    </nav>
  )
}

export function projectIcon(project: ProjectCard) {
  if (project.missing) return 'warning'
  return project.markers.includes('git') ? 'git' : 'folder'
}

/**
 * 启动时按最近使用排列，之后保持不动，只有固定会改变位置。
 * 否则每次点击项目都会让它从鼠标下跳走。
 */
function useSteadyOrder(projects: ProjectCard[]): ProjectCard[] {
  const seen = useRef(new Map<ProjectId, number>())
  for (const { id } of projects) {
    if (!seen.current.has(id)) seen.current.set(id, seen.current.size)
  }
  const place = ({ id }: ProjectCard) => seen.current.get(id) ?? 0
  return projects.toSorted((a, b) => Number(b.pinned) - Number(a.pinned) || place(a) - place(b))
}
