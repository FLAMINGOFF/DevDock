import { useMutation } from '@tanstack/react-query'
import { type ReactNode, useState } from 'react'
import { useNavigation } from '../../app/navigation'
import { useReport, useSpace } from '../../bridge/space'
import type {
  Issue,
  LinkedFolder,
  MissingItem,
  Overview,
  RootView,
  ScannedFolder,
  ScannedProject,
  ScanReport,
  Skipped,
} from '../../bridge/types'
import { Button } from '../../components/Button'
import { Tag, Time } from '../../components/bits'
import { count } from '../../components/format'
import { Icon } from '../../components/Icon'
import { Problem } from '../../components/Problem'
import { MARKERS, MISSING, SKIPPED } from './labels'
import { RemoveRoot } from './RemoveRoot'
import { useScans } from './scans'

export function ScanPage({ root, overview }: { root: RootView; overview: Overview }) {
  const { api } = useSpace()
  const scans = useScans()
  const report = useReport(root.id)
  const [removing, setRemoving] = useState(false)
  const scan = scans.of(root.id)
  return (
    <>
      <header>
        <div className="line">
          <h1>扫描结果</h1>
          <div className="bar">
            {root.scanning ? (
              <Button icon="close" onClick={() => void api.cancelScan(root.id)}>
                停止扫描
              </Button>
            ) : (
              <Button icon="refresh" onClick={() => scans.start(root.id)}>
                重新扫描
              </Button>
            )}
            <Button onClick={() => setRemoving(true)}>移除工作区…</Button>
          </div>
        </div>
        <p className="cap facts">
          <code>{root.path}</code>
          {root.scanning ? (
            <span role="status">
              正在扫描
              {scan?.progress &&
                `，已查看 ${count(scan.progress.folders)} 个目录，找到 ${count(scan.progress.projects)} 个项目`}
            </span>
          ) : (
            root.scannedMs !== null && (
              <span>
                上次完整扫描：
                <Time ms={root.scannedMs} />
              </span>
            )
          )}
        </p>
      </header>
      {scan?.failure && <Problem failure={scan.failure} retry={() => scans.start(root.id)} />}
      {report.data && <Report report={report.data} overview={overview} />}
      {report.data === null && !root.scanning && !scan?.failure && (
        <p className="empty">本次启动后还没有扫描这个工作区。</p>
      )}
      {removing && <RemoveRoot root={root} onClose={() => setRemoving(false)} />}
    </>
  )
}

function Report({ report, overview }: { report: ScanReport; overview: Overview }) {
  const { projects, linked, folders, skipped, missing, issues } = report
  return (
    <>
      {report.completeness !== 'complete' && (
        <p className="note warn">
          {report.completeness === 'cancelled'
            ? '扫描已停止。没有核实的内容保持原样，不会当作已删除。'
            : '有些目录没有读到。没有核实的内容保持原样，不会当作已删除。'}
        </p>
      )}
      <Group title="项目" size={projects.length} open>
        {projects.length === 0 && (
          <p className="cap">
            {linked.length === 0
              ? '没有发现带项目标记的目录。'
              : '这里没有单独的项目，只有其他项目的工作树。'}
          </p>
        )}
        {projects.map(project => (
          <ProjectRow key={project.projectId} project={project} overview={overview} />
        ))}
      </Group>
      <Group title="其他项目的工作树" size={linked.length} open>
        {linked.map(folder => (
          <LinkedRow key={folder.rel} folder={folder} overview={overview} />
        ))}
      </Group>
      <Group title="找不到的目录" size={missing.length} open>
        {missing.map(item => (
          <MissingRow key={item.displayPath} item={item} />
        ))}
      </Group>
      <Group title="没有读到的位置" size={issues.length} open>
        {issues.map(issue => (
          <IssueRow key={`${issue.rel} ${issue.code}`} issue={issue} />
        ))}
      </Group>
      <Group title="普通目录" size={folders.length} open>
        {folders.map(folder => (
          <FolderRow key={folder.rel} folder={folder} report={report} overview={overview} />
        ))}
      </Group>
      <Group title="已跳过" size={skipped.length}>
        {skipped.map(item => (
          <SkippedRow key={item.rel} item={item} />
        ))}
      </Group>
    </>
  )
}

/** 空的分组不显示，项目除外：没有项目本身就是需要说明的结果。 */
function Group(props: { title: string; size: number; open?: boolean; children: ReactNode }) {
  if (props.size === 0 && props.title !== '项目') return null
  return (
    <details open={props.open}>
      <summary>
        <Icon name="arrow" />
        <h2>{props.title}</h2>
        <span className="cap">{count(props.size)}</span>
      </summary>
      <div className="rows">{props.children}</div>
    </details>
  )
}

function ProjectRow({ project, overview }: { project: ScannedProject; overview: Overview }) {
  const { api } = useSpace()
  const { openProject } = useNavigation()
  const card = overview.projects.find(card => card.id === project.projectId)
  const access = useMutation({
    mutationFn: (allowed: boolean) => api.setGitAccess(project.projectId, allowed),
  })
  const restore = useMutation({
    mutationFn: () => api.editProject(project.projectId, { hidden: false }),
  })
  // 报告是扫描当时的内容。之后被并入其他项目的条目不再单独操作。
  if (!card) return null
  const git = project.markers.includes('git')
  const failure = access.error ?? access.data?.issue ?? restore.error
  return (
    <div className="row wrap">
      <Icon name={git ? 'git' : 'folder'} />
      <div className="grow">
        <b>{card.name}</b>
        <div className="cap facts">
          <code>{project.rel || '工作区自身'}</code>
          <span>{project.markers.map(marker => MARKERS[marker]).join('、')}</span>
          {project.linked.length > 0 && <span>另有 {project.linked.length} 个工作树目录</span>}
        </div>
      </div>
      {git && card.gitAccess === 'allowed' && <Tag tone="yes">已允许读取 Git</Tag>}
      {git && card.gitAccess !== 'allowed' && (
        <Button
          kind="primary"
          busy={access.isPending}
          aria-label={`允许读取 ${card.name} 的 Git 状态`}
          onClick={() => access.mutate(true)}
        >
          允许读取 Git
        </Button>
      )}
      {card.hidden ? (
        <Button busy={restore.isPending} onClick={() => restore.mutate()}>
          恢复到列表
        </Button>
      ) : (
        <Button aria-label={`打开 ${card.name}`} onClick={() => openProject(card.id)}>
          打开
        </Button>
      )}
      {failure && <Problem failure={failure} />}
    </div>
  )
}

/** 工作树在这里，它的项目在别处。 */
function LinkedRow({ folder, overview }: { folder: LinkedFolder; overview: Overview }) {
  const { openProject } = useNavigation()
  const card = overview.projects.find(card => card.id === folder.projectId)
  if (!card) return null
  return (
    <div className="row wrap">
      <Icon name="git" />
      <div className="grow">
        <code>{folder.rel || '工作区自身'}</code>
        <div className="cap facts">
          <span>属于项目「{card.name}」</span>
          <code>{card.path}</code>
          {card.gitAccess !== 'allowed' && <span>允许读取它的 Git 之后才会显示这个工作树</span>}
        </div>
      </div>
      <Button aria-label={`打开 ${card.name}`} onClick={() => openProject(card.id)}>
        打开
      </Button>
    </div>
  )
}

function FolderRow(props: { folder: ScannedFolder; report: ScanReport; overview: Overview }) {
  const { folder, report, overview } = props
  const { api } = useSpace()
  const { openProject } = useNavigation()
  const register = useMutation({
    mutationFn: () => api.registerFolder(report.rootId, folder.rel),
  })
  // 登记之后报告不会立刻重写，以项目列表为准。它也可能早已从另一个互相嵌套的工作区登记过。
  const registered = overview.projects.find(
    card => card.id === register.data || (card.rootId === report.rootId && card.rel === folder.rel),
  )
  const owners = overview.projects.filter(card => folder.materialOf.includes(card.id))
  return (
    <div className="row wrap">
      <Icon name="folder" />
      <code className="grow">{folder.rel}</code>
      {owners.length > 0 && (
        <span className="cap">{owners.map(card => card.name).join('、')} 的资料</span>
      )}
      {registered ? (
        <Button onClick={() => openProject(registered.id)}>打开</Button>
      ) : (
        owners.length === 0 && (
          <Button
            busy={register.isPending}
            aria-label={`把 ${folder.rel} 登记为项目`}
            onClick={() => register.mutate()}
          >
            登记为项目
          </Button>
        )
      )}
      {register.error && <Problem failure={register.error} />}
    </div>
  )
}

function MissingRow({ item }: { item: MissingItem }) {
  const { openProject } = useNavigation()
  return (
    <div className="row wrap">
      <Icon name="warning" />
      <div className="grow">
        <code>{item.displayPath}</code>
        <div className="cap">{MISSING[item.kind]}，书签和确认过的关联仍然保留</div>
      </div>
      <Button onClick={() => openProject(item.projectId)}>查看并重新定位</Button>
    </div>
  )
}

function IssueRow({ issue }: { issue: Issue }) {
  return (
    <div className="row">
      <Icon name="warning" />
      <div className="grow">
        <code>{issue.rel || '工作区自身'}</code>
        <div className="cap">{issue.message}</div>
      </div>
    </div>
  )
}

function SkippedRow({ item }: { item: Skipped }) {
  return (
    <div className="row">
      <code className="grow">{item.rel}</code>
      <span className="cap">{SKIPPED[item.reason]}</span>
    </div>
  )
}
