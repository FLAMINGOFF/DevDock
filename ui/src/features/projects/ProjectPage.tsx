import { type ReactNode, useState } from 'react'
import { type ProjectPlace, type Tab, useNavigation } from '../../app/navigation'
import { useOpen } from '../../app/notice'
import { useProject, useWorktreeStatus } from '../../bridge/space'
import type { AppError, ProjectView, WorktreeView } from '../../bridge/types'
import { Button, IconButton } from '../../components/Button'
import { Loading } from '../../components/bits'
import { count } from '../../components/format'
import { Icon, type IconName } from '../../components/Icon'
import { Problem } from '../../components/Problem'
import { MaterialsTab } from '../materials/MaterialsTab'
import { BookmarkDialog } from '../resume/BookmarkDialog'
import { ChangesTab } from '../revisions/ChangesTab'
import { CompareTab } from '../revisions/CompareTab'
import { TasksTab } from '../tasks/TasksTab'
import { FolderContents } from './FolderContents'
import { GitAccess, useGitAccess } from './GitAccess'
import { MARKERS } from './labels'
import { ProjectSettings } from './ProjectSettings'
import { Relocate } from './Relocate'
import { awayTree, currentTab, currentTree, tabsOf } from './selection'
import { useRepositoryCheck, useWatch } from './tracking'
import { Worktrees } from './Worktrees'

export function ProjectPage({ place }: { place: ProjectPlace }) {
  const { go } = useNavigation()
  const view = useProject(place.projectId)
  // 项目可能已经移除，或者并入了另一个项目。此时不再显示上次读到的内容。
  const gone = view.error?.code === 'NOT_FOUND'
  if (view.data && !gone) return <Project view={view.data} place={place} />
  if (!view.error) return <Loading />
  return (
    <Problem failure={view.error} retry={() => void view.refetch()}>
      <Button onClick={() => go({ page: 'home' })}>回到首页</Button>
    </Problem>
  )
}

function Project({ view, place }: { view: ProjectView; place: ProjectPlace }) {
  const { project, presence } = view
  const git = project.markers.includes('git')
  const allowed = git && project.gitAccess === 'allowed'
  const tree = currentTree(view, place)
  const check = useRepositoryCheck(project.id, allowed)
  const failure = check.error ?? view.issue
  // 读不了仓库时也不能监听。问题解决之后重新开始，仓库可能已经换过。
  const watchable = (tree ? tree.presence : presence) === 'present' && !failure
  const unwatched = useWatch(project.id, tree?.id ?? null, watchable)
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
      {/* 工作树换成别的内容时，列表里已经写明原因，刷新也没有用。 */}
      {unwatched && unwatched.code !== 'REPO_CHANGED' && (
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
      {git && !allowed && (
        <>
          <GitAccess project={project} />
          <h2>任务与服务</h2>
          <TasksTab view={view} tree={null} place={place} />
        </>
      )}
      {allowed && (
        <>
          <Unreadable view={view} failure={failure} recheck={refresh} />
          <Repository view={view} tree={tree} place={place} />
        </>
      )}
      {!git && <Folder view={view} place={place} />}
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

/**
 * 读不了仓库的原因。仓库身份变了时，用户确认仍是同一个项目之后才改绑。
 *
 * 重新核对的途中 `failure` 会暂时为空。这个组件一直在页面上，才不会忘记上次没能改绑的原因。
 */
function Unreadable(props: { view: ProjectView; failure: AppError | null; recheck: () => void }) {
  const { view, failure, recheck } = props
  const access = useGitAccess(view.project.id)
  if (!failure || view.presence !== 'present') return null
  if (failure.code !== 'REPO_CHANGED') return <Problem failure={failure} />
  const refused = access.error ?? access.data?.issue
  return (
    <>
      <Problem failure={failure}>
        <Button busy={access.isPending} onClick={() => access.mutate(true, { onSuccess: recheck })}>
          确认使用现在的仓库
        </Button>
      </Problem>
      {refused && <Problem failure={refused} />}
    </>
  )
}

const TABS: Record<Tab, { name: string; icon: IconName }> = {
  files: { name: '项目文件', icon: 'folder' },
  materials: { name: '关联资料', icon: 'folder' },
  compare: { name: '版本对比', icon: 'compare' },
  changes: { name: '本地改动', icon: 'edit' },
  tasks: { name: '任务与服务', icon: 'terminal' },
}

function Tabs(props: { tabs: Tab[]; current: Tab; badges?: Partial<Record<Tab, ReactNode>> }) {
  const { tabs, current, badges = {} } = props
  const { choose } = useNavigation()
  return (
    <nav className="tabs" aria-label="项目内容">
      {tabs.map(tab => (
        <button
          key={tab}
          type="button"
          aria-current={tab === current}
          onClick={() => choose({ tab })}
        >
          <Icon name={TABS[tab].icon} />
          {TABS[tab].name}
          {badges[tab]}
        </button>
      ))}
    </nav>
  )
}

function Folder({ view, place }: { view: ProjectView; place: ProjectPlace }) {
  const tab = currentTab(view, place)
  return (
    <>
      <Tabs tabs={tabsOf(view)} current={tab} />
      {tab === 'files' && (
        <FolderContents view={view} file={place.materialId === null ? place.file : null} />
      )}
      {tab === 'tasks' && <TasksTab view={view} tree={null} place={place} />}
    </>
  )
}

function Repository(props: { view: ProjectView; tree: WorktreeView | null; place: ProjectPlace }) {
  const { view, tree, place } = props
  const tab = currentTab(view, place)
  const lost = place.worktreeId !== null && tree !== null && tree.id !== place.worktreeId
  const away = awayTree(view, place)
  return (
    <>
      {lost && (
        <p className="note warn">
          {away ? (
            <>
              <code>{away.path}</code> 不在任何工作区里，把它所在的目录添加为工作区后才能查看。
            </>
          ) : (
            '之前选中的工作树已经不在这个仓库里，'
          )}
          现在显示的是 <code>{tree.path}</code>。
        </p>
      )}
      <Worktrees view={view} selected={tree} />
      <Tabs
        tabs={tabsOf(view)}
        current={tab}
        badges={{
          materials: <Badge value={active(view)} />,
          changes: tree && <ChangedFiles view={view} tree={tree} />,
        }}
      />
      {tab === 'materials' && <MaterialsTab view={view} tree={tree} place={place} />}
      {tab === 'compare' && <CompareTab view={view} tree={tree} place={place} />}
      {tab === 'changes' && <ChangesTab view={view} tree={tree} />}
      {tab === 'tasks' && <TasksTab view={view} tree={tree} place={place} />}
    </>
  )
}

function active(view: ProjectView): number {
  return view.materials.filter(material => material.state !== 'ignored').length
}

function ChangedFiles({ view, tree }: { view: ProjectView; tree: WorktreeView }) {
  const status = useWorktreeStatus(view.project.id, tree)
  if (!status.data) return null
  const { files, untrackedFolders } = status.data.summary
  // 没有逐个列出的目录，里面至少有一个文件。
  return <Badge value={files + untrackedFolders} atLeast={untrackedFolders > 0} />
}

function Badge({ value, atLeast }: { value: number; atLeast?: boolean }) {
  if (value === 0) return null
  return (
    <span className="badge">
      {count(value)}
      {atLeast && '+'}
    </span>
  )
}
