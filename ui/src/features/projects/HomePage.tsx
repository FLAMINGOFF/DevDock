import { useEffect } from 'react'
import { placeOfRun, useNavigation } from '../../app/navigation'
import { useActiveRuns } from '../../bridge/space'
import type { BookmarkView, Overview, ProjectCard } from '../../bridge/types'
import { Button } from '../../components/Button'
import { Tag, Time } from '../../components/bits'
import { shortOid } from '../../components/format'
import { Icon } from '../../components/Icon'
import { titleOf } from '../resume/title'
import { runState } from '../tasks/labels'
import { MARKERS } from './labels'
import { useAddRoot } from './scans'
import { Welcome } from './Welcome'

export function HomePage({ overview }: { overview: Overview }) {
  const { roots, projects, bookmarks } = overview
  const add = useAddRoot()
  // 项目已经可以点击。测量启动时间时读取它，见 tests/desktop/measure.mjs。
  useEffect(() => void performance.mark('projects'), [])
  if (roots.length === 0) return <Welcome />
  const visible = projects.filter(project => !project.hidden)
  return (
    <>
      <Running projects={projects} />
      {bookmarks.length > 0 && (
        <section>
          <h2>继续上次的工作</h2>
          <ul className="rows">
            {bookmarks.map(bookmark => (
              <Continue key={bookmark.id} bookmark={bookmark} projects={projects} />
            ))}
          </ul>
        </section>
      )}
      <section>
        <div className="line">
          <h2>项目</h2>
          <Button icon="plus" busy={add.isPending} onClick={() => add.mutate()}>
            添加工作区
          </Button>
        </div>
        {visible.length > 0 ? (
          <ul className="cards">
            {visible.map(project => (
              <Card key={project.id} project={project} />
            ))}
          </ul>
        ) : (
          <NothingYet overview={overview} />
        )}
      </section>
    </>
  )
}

/** 窗口较窄时没有侧栏，从这里回到仍在运行的任务。 */
function Running({ projects }: { projects: ProjectCard[] }) {
  const { openProject } = useNavigation()
  const runs = useActiveRuns().data ?? []
  if (runs.length === 0) return null
  return (
    <section>
      <h2>正在运行</h2>
      <ul className="rows">
        {runs.map(run => {
          const { label, tone } = runState(run)
          return (
            <li key={run.id} className="row">
              <div className="grow">
                <b>{run.name}</b>
                <div className="cap facts">
                  <span>{projects.find(project => project.id === run.projectId)?.name}</span>
                  <Tag tone={tone}>{label}</Tag>
                  {run.port !== null && <span>端口 {run.port}</span>}
                </div>
              </div>
              <Button icon="terminal" onClick={() => openProject(run.projectId, placeOfRun(run))}>
                查看
              </Button>
            </li>
          )
        })}
      </ul>
    </section>
  )
}

function Continue({ bookmark, projects }: { bookmark: BookmarkView; projects: ProjectCard[] }) {
  const { go } = useNavigation()
  const project = projects.find(project => project.id === bookmark.projectId)
  return (
    <li className="row">
      <div className="grow">
        <b>{titleOf(bookmark)}</b>
        <div className="cap facts">
          <span>{project?.name}</span>
          {bookmark.note && bookmark.material && <span>{bookmark.material}</span>}
          {(bookmark.note || bookmark.material) && bookmark.task && <span>{bookmark.task}</span>}
          {bookmark.head && <code>{shortOid(bookmark.head)}</code>}
          <span>
            <Time ms={bookmark.savedMs} />
            保存
          </span>
        </div>
      </div>
      <Button
        kind="primary"
        icon="bookmark"
        onClick={() => go({ page: 'resume', bookmarkId: bookmark.id })}
      >
        继续
      </Button>
    </li>
  )
}

function Card({ project }: { project: ProjectCard }) {
  const { openProject } = useNavigation()
  const git = project.markers.includes('git')
  const kinds = project.markers.filter(marker => marker !== 'git').map(marker => MARKERS[marker])
  return (
    <li>
      <button type="button" className="card" onClick={() => openProject(project.id)}>
        <span className="card-name">
          <Icon name={git ? 'git' : 'folder'} />
          <b>{project.name}</b>
          {project.pinned && <Tag>已固定</Tag>}
          {project.missing && <Tag tone="warn">找不到目录</Tag>}
        </span>
        <span className="cap">{project.rel || project.path}</span>
        <span className="cap facts">
          {git ? <GitFacts project={project} /> : <span>普通目录</span>}
          {kinds.length > 0 && <span>{kinds.join('、')}</span>}
        </span>
        <span className="cap">
          {project.lastOpenedMs === null ? (
            '还没有打开过'
          ) : (
            <>
              上次打开：
              <Time ms={project.lastOpenedMs} />
            </>
          )}
        </span>
      </button>
    </li>
  )
}

function GitFacts({ project }: { project: ProjectCard }) {
  if (project.gitAccess !== 'allowed') return <span>Git 仓库，尚未允许读取</span>
  if (project.worktrees === 0) return <span>Git 仓库</span>
  return (
    <>
      <span>{project.branch ?? '分离 HEAD'}</span>
      {project.head ? <code>{shortOid(project.head)}</code> : <span>尚无提交</span>}
      {project.worktrees > 1 && <span>{project.worktrees} 个工作树</span>}
    </>
  )
}

function NothingYet({ overview }: { overview: Overview }) {
  const { go } = useNavigation()
  return (
    <div className="empty">
      <p>工作区里还没有列入的项目。普通目录可以在扫描结果中登记，移除过的项目也在那里恢复。</p>
      <div className="bar">
        {overview.roots.map(root => (
          <Button key={root.id} icon="folder" onClick={() => go({ page: 'scan', rootId: root.id })}>
            查看 {root.path}
          </Button>
        ))}
      </div>
    </div>
  )
}
