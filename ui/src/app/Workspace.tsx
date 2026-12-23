import { machine } from '../bridge/commands'
import { useLiveUpdates, useOverview, useSpace } from '../bridge/space'
import type { Overview, RootView } from '../bridge/types'
import { Button, IconButton } from '../components/Button'
import { Loading, Time } from '../components/bits'
import { Icon, Logo } from '../components/Icon'
import { Problem } from '../components/Problem'
import { HomePage } from '../features/projects/HomePage'
import { ProjectPage } from '../features/projects/ProjectPage'
import { Rail } from '../features/projects/Rail'
import { ScanPage } from '../features/projects/ScanPage'
import { ScansProvider } from '../features/projects/scans'
import { ResumePage } from '../features/resume/ResumePage'
import { SearchBox } from '../features/search/SearchBox'
import { SettingsPage } from '../features/settings/SettingsPage'
import { useSample } from './App'
import { NavigationContext, useNavigation, useNavigationState, type View } from './navigation'
import { NoticeProvider, useNotice } from './notice'

/** 一份数据对应的完整界面。真实工作区和样例各有一个，互不共享状态。 */
export function Workspace() {
  const overview = useOverview()
  useLiveUpdates(overview.isSuccess)
  const navigation = useNavigationState()
  const { data } = overview
  return (
    <NavigationContext value={navigation}>
      <NoticeProvider>
        <ScansProvider>
          <div className="desk">
            <Header overview={data} />
            {data ? (
              <div className="layout">
                {data.roots.length > 0 && <Rail overview={data} />}
                <main key={identity(navigation.view)}>
                  <Page view={navigation.view} overview={data} />
                </main>
              </div>
            ) : (
              <main>
                {overview.error ? (
                  <Problem failure={overview.error} retry={() => void overview.refetch()}>
                    <Button onClick={() => void machine.openDataFolder().catch(() => {})}>
                      打开数据目录
                    </Button>
                  </Problem>
                ) : (
                  <Loading />
                )}
              </main>
            )}
            <Foot overview={data} />
          </div>
        </ScansProvider>
      </NoticeProvider>
    </NavigationContext>
  )
}

/** 换到另一页时从头显示，同一页里的选择不影响滚动位置。 */
function identity(view: View): string {
  switch (view.page) {
    case 'project':
      return view.projectId
    case 'scan':
      return view.rootId
    case 'resume':
      return view.bookmarkId
    default:
      return view.page
  }
}

function Page({ view, overview }: { view: View; overview: Overview }) {
  switch (view.page) {
    case 'home':
      return <HomePage overview={overview} />
    case 'settings':
      return <SettingsPage overview={overview} />
    case 'resume':
      return <ResumePage bookmarkId={view.bookmarkId} />
    case 'project':
      return <ProjectPage place={view} />
    case 'scan': {
      const root = overview.roots.find(root => root.id === view.rootId)
      return root ? (
        <ScanPage root={root} overview={overview} />
      ) : (
        <p className="empty">这个工作区已经移除。</p>
      )
    }
  }
}

function Header({ overview }: { overview: Overview | undefined }) {
  const { view, go, openProject } = useNavigation()
  const sample = useSample()
  const projects = overview?.projects.filter(project => !project.hidden) ?? []
  const current = view.page === 'project' ? view.projectId : ''
  return (
    <header className="head">
      <button type="button" className="word" onClick={() => go({ page: 'home' })}>
        <Logo />
        DevDock
      </button>
      {sample.active && (
        <span className="sample">
          <span>样例工作区 · 内容全部虚构</span>
          <Button onClick={sample.leave}>返回我的工作区</Button>
        </span>
      )}
      {projects.length > 0 && (
        <select
          className="narrow"
          aria-label="切换项目"
          value={current}
          onChange={event => openProject(event.target.value)}
        >
          {current === '' && <option value="">选择项目</option>}
          {projects.map(project => (
            <option key={project.id} value={project.id}>
              {project.name}
            </option>
          ))}
        </select>
      )}
      {overview && overview.projects.length > 0 && <SearchBox />}
      {overview && (
        <IconButton label="设置" icon="settings" onClick={() => go({ page: 'settings' })} />
      )}
    </header>
  )
}

function Foot({ overview }: { overview: Overview | undefined }) {
  const { space } = useSpace()
  const { notice, clear } = useNotice()
  if (notice && 'failure' in notice) {
    return (
      <footer className="foot failed">
        <Problem failure={notice.failure}>
          <IconButton label="关闭提示" icon="close" onClick={clear} />
        </Problem>
      </footer>
    )
  }
  return (
    <footer className="foot">
      <span role="status">
        {notice && (
          <>
            <Icon name="check" /> {notice.text}
          </>
        )}
      </span>
      {space === 'sample' ? (
        <span>改动只影响样例</span>
      ) : (
        overview && <Scanned roots={overview.roots} />
      )}
    </footer>
  )
}

/** 列表里的内容最早可能是什么时候的。有好几个工作区时，以最久没有完整扫描过的那个为准。 */
function Scanned({ roots }: { roots: RootView[] }) {
  const times = roots.flatMap(root => root.scannedMs ?? [])
  if (times.length < roots.length) {
    return roots.some(root => root.scanning) ? null : <span>有工作区还没有完整扫描过</span>
  }
  if (times.length === 0) return null
  return (
    <span>
      {roots.length > 1 && '全部工作区'}上次完整扫描：
      <Time ms={Math.min(...times)} />
    </span>
  )
}
