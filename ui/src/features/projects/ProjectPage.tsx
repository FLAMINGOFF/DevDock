import { type ReactNode, useEffect, useState } from 'react'
import { type ProjectPlace, type Tab, useNavigation } from '../../app/navigation'
import { useOpen } from '../../app/notice'
import { useProject, useWorktreeStatus } from '../../bridge/space'
import type { ProjectView, WorktreeView } from '../../bridge/types'
import { Button, IconButton } from '../../components/Button'
import { Loading } from '../../components/bits'
import { count } from '../../components/format'
import { Icon, type IconName } from '../../components/Icon'
import { Problem } from '../../components/Problem'
import { MaterialsTab } from '../materials/MaterialsTab'
import { BookmarkDialog } from '../resume/BookmarkDialog'
import { ChangesTab } from '../revisions/ChangesTab'
import { CompareTab } from '../revisions/CompareTab'
import { FolderContents } from './FolderContents'
import { GitAccess, useGitAccess } from './GitAccess'
import { MARKERS } from './labels'
import { ProjectSettings } from './ProjectSettings'
import { Relocate } from './Relocate'
import { useRepositoryCheck, useWatch } from './tracking'
import { Worktrees } from './Worktrees'

export function ProjectPage({ place }: { place: ProjectPlace }) {
  const { go } = useNavigation()
  const view = useProject(place.projectId)
  if (view.data) return <Project view={view.data} place={place} />
  if (!view.error) return <Loading />
  return (
    <Problem failure={view.error} retry={() => void view.refetch()}>
      <Button onClick={() => go({ page: 'home' })}>回到首页</Button>
    </Problem>
  )
}

function Project({ view, place }: { view: ProjectView; place: ProjectPlace }) {
  const { openProject } = useNavigation()
  const { project, presence } = view
  const git = project.markers.includes('git')
  const allowed = git && project.gitAccess === 'allowed'
  const tree =
    view.worktrees.find(tree => tree.id === place.worktreeId) ??
    view.worktrees.find(tree => tree.main) ??
    view.worktrees[0] ??
    null

  const check = useRepositoryCheck(project.id, allowed)
  const watched = tree ? tree.presence : presence
  const unwatched = useWatch(project.id, tree?.id ?? null, watched === 'present')
  const owner = check.data
  useEffect(() => {
    // 这个目录其实是另一个项目的工作树，核对后已经并入那个项目。
    if (owner !== undefined && owner !== project.id) openProject(owner)
  }, [owner, project.id, openProject])

  const refresh = () => void check.refetch()
  return (
    <>
      <Header
        view={view}
        tree={tree}
        place={place}
        refreshing={check.isFetching}
        onRefresh={refresh}
      />
      {unwatched && presence === 'present' && (
        <p className="note">这个目录的变化不能自动显示，请用刷新按钮更新。</p>
      )}
      {presence === 'missing' && <Relocate view={view} />}
      {presence === 'unknown' && (
        <Problem
          failure={{
            code: 'ACCESS_DENIED',
            message: '暂时读不到这个目录，可能是磁盘没有连接或没有权限。下面是上次的记录。',
          }}
          retry={refresh}
        />
      )}
      {!git && <FolderContents view={view} file={place.file} />}
      {git && !allowed && <GitAccess project={project} />}
      {allowed && (
        <Repository view={view} tree={tree} place={place} failure={check.error ?? view.issue}>
          {check.error?.code === 'REPO_CHANGED' && <Rebind view={view} />}
        </Repository>
      )}
    </>
  )
}

function Header(props: {
  view: ProjectView
  tree: WorktreeView | null
  place: ProjectPlace
  refreshing: boolean
  onRefresh: () => void
}) {
  const { view, tree, place, refreshing, onRefresh } = props
  const { project } = view
  const open = useOpen()
  const [dialog, setDialog] = useState<'bookmark' | 'settings' | null>(null)
  const there = (tree ?? view).presence !== 'missing'
  const target = tree
    ? ({ kind: 'worktree', projectId: project.id, worktreeId: tree.id, file: null } as const)
    : ({ kind: 'project', projectId: project.id, file: null } as const)
  const kinds = project.markers.filter(marker => marker !== 'git').map(marker => MARKERS[marker])
  return (
    <header>
      <div className="line">
        <h1>{project.name}</h1>
        <div className="bar">
          <IconButton
            label="刷新"
            icon="refresh"
            aria-busy={refreshing}
            disabled={refreshing}
            onClick={onRefresh}
          />
          {there && (
            <>
              <IconButton label="打开目录" icon="folder" onClick={() => open(target, 'reveal')} />
              <IconButton label="用编辑器打开" icon="code" onClick={() => open(target, 'edit')} />
            </>
          )}
          <IconButton label="项目设置" icon="settings" onClick={() => setDialog('settings')} />
          {there && (
            <Button kind="primary" icon="bookmark" onClick={() => setDialog('bookmark')}>
              保存位置
            </Button>
          )}
        </div>
      </div>
      <p className="cap facts">
        {/* 有工作树时，每一行都写明了各自的位置。 */}
        {!tree && <code>{project.path}</code>}
        <span>{project.markers.includes('git') ? 'Git 仓库' : '普通目录'}</span>
        {kinds.length > 0 && <span>{kinds.join('、')}</span>}
      </p>
      {dialog === 'bookmark' && (
        <BookmarkDialog view={view} tree={tree} place={place} onClose={() => setDialog(null)} />
      )}
      {dialog === 'settings' && (
        <ProjectSettings project={project} onClose={() => setDialog(null)} />
      )}
    </header>
  )
}

/** 仓库身份变了。用户确认仍是同一个项目之后才改绑。 */
function Rebind({ view }: { view: ProjectView }) {
  const access = useGitAccess(view.project.id)
  return (
    <Button busy={access.isPending} onClick={() => access.mutate(true)}>
      确认使用现在的仓库
    </Button>
  )
}

const TABS: { tab: Tab; name: string; icon: IconName }[] = [
  { tab: 'materials', name: '关联资料', icon: 'folder' },
  { tab: 'compare', name: '版本对比', icon: 'compare' },
  { tab: 'changes', name: '本地改动', icon: 'edit' },
]

function Repository(props: {
  view: ProjectView
  tree: WorktreeView | null
  place: ProjectPlace
  failure: Parameters<typeof Problem>[0]['failure'] | null
  children: ReactNode
}) {
  const { view, tree, place, failure, children } = props
  const { choose } = useNavigation()
  const lost = place.worktreeId !== null && tree !== null && tree.id !== place.worktreeId
  return (
    <>
      {failure && view.presence === 'present' && <Problem failure={failure}>{children}</Problem>}
      {lost && (
        <p className="note warn">
          之前选中的工作树已经不在这个仓库里，现在显示的是
          <code>{tree.path}</code>。
        </p>
      )}
      <Worktrees view={view} selected={tree} />
      <nav className="tabs" aria-label="项目内容">
        {TABS.map(({ tab, name, icon }) => (
          <button
            key={tab}
            type="button"
            aria-current={place.tab === tab}
            onClick={() => choose({ tab })}
          >
            <Icon name={icon} />
            {name}
            {tab === 'materials' && <Badge value={active(view)} />}
            {tab === 'changes' && tree && <ChangedFiles view={view} tree={tree} />}
          </button>
        ))}
      </nav>
      {place.tab === 'materials' && <MaterialsTab view={view} tree={tree} place={place} />}
      {place.tab === 'compare' && <CompareTab view={view} tree={tree} place={place} />}
      {place.tab === 'changes' && <ChangesTab view={view} tree={tree} />}
    </>
  )
}

function active(view: ProjectView): number {
  return view.materials.filter(material => material.state !== 'ignored').length
}

function ChangedFiles({ view, tree }: { view: ProjectView; tree: WorktreeView }) {
  const status = useWorktreeStatus(view.project.id, tree)
  return <Badge value={status.data?.summary.files ?? 0} />
}

function Badge({ value }: { value: number }) {
  return value > 0 ? <span className="badge">{count(value)}</span> : null
}
