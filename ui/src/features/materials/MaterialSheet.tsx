import { useMutation } from '@tanstack/react-query'
import { useEffect, useRef, useState } from 'react'
import { useNavigation } from '../../app/navigation'
import { useNotice, useOpen } from '../../app/notice'
import { useMaterial, useSpace } from '../../bridge/space'
import type {
  CommitInfo,
  MaterialDetail,
  MaterialView,
  OpenTarget,
  ProjectView,
  RegisteredAs,
  ReviewDecision,
  WorktreeView,
} from '../../bridge/types'
import { Button, IconButton } from '../../components/Button'
import { Loading, Time } from '../../components/bits'
import { Icon } from '../../components/Icon'
import { Problem } from '../../components/Problem'
import { RevisionDialog } from '../revisions/RevisionDialog'
import { Files } from './Files'
import { StateTag } from './MaterialsTab'

interface Props {
  view: ProjectView
  tree: WorktreeView | null
  material: MaterialView
  /** 由用户点选，而不是默认显示的第一份。 */
  chosen: boolean
  file: string | null
  /** 忽略之后接着显示的资料。 */
  next: MaterialView | null
}

const DONE: Record<ReviewDecision['kind'], string> = {
  confirm: '已确认',
  ignore: '已忽略',
  reopen: '已改回待确认',
}

export function MaterialSheet({ view, tree, material, chosen, file, next }: Props) {
  const { api } = useSpace()
  const { choose } = useNavigation()
  const { say } = useNotice()
  const open = useOpen()
  const [picking, setPicking] = useState(false)
  const projectId = view.project.id
  const detail = useMaterial(projectId, material.id)
  const review = useMutation({
    // 带上界面上显示的状态。资料在这期间变了的话，核心会拒绝写入并要求刷新。
    mutationFn: (decision: ReviewDecision) =>
      api.reviewMaterial(
        projectId,
        material.id,
        { state: material.state, oid: material.oid },
        decision,
      ),
    onSuccess: (_, decision) =>
      say(`${DONE[decision.kind]} · ${material.title ?? material.folder}`),
  })
  const decide = (decision: ReviewDecision) => {
    // 正在处理的就是用户选中的这一份，之后列表怎样变化都不会换成别的。
    choose({ materialId: material.id, file })
    review.mutate(decision, {
      // 回应到达之前已经去看别的资料或项目时，这一段不会执行，不影响那边的选择。
      onSuccess: () => {
        if (decision.kind === 'ignore') choose({ materialId: next?.id ?? null, file: null })
        setPicking(false)
      },
    })
  }
  const target = (file: string | null): OpenTarget => ({
    kind: 'material',
    projectId,
    materialId: material.id,
    file,
  })
  const confirm = (oid: string) => decide({ kind: 'confirm', oid })

  const sheet = useRef<HTMLElement>(null)
  useEffect(() => {
    // 窄窗口里详情排在列表下方，点选之后滚动过去。
    const list = sheet.current?.previousElementSibling
    const below = list instanceof HTMLElement && list.offsetTop < (sheet.current?.offsetTop ?? 0)
    if (chosen && below) sheet.current?.scrollIntoView()
  }, [chosen])

  return (
    <article className="sheet" ref={sheet}>
      <header className="line">
        <h2>{material.title ?? material.folder}</h2>
        <StateTag material={material} />
      </header>
      {material.presence === 'missing' && <Move view={view} material={material} />}
      {material.registered && <Registered now={material.registered} />}
      {detail.data ? (
        <Evidence view={view} detail={detail.data} busy={review.isPending} onConfirm={confirm} />
      ) : (
        !detail.error && <Loading />
      )}
      {detail.error && <Problem failure={detail.error} retry={() => void detail.refetch()} />}
      <div className="bar">
        <Decisions
          material={material}
          busy={review.isPending}
          onDecide={decide}
          onPick={() => setPicking(true)}
        />
        {material.oid && (
          <Button
            icon="compare"
            onClick={() =>
              choose({
                tab: 'compare',
                materialId: material.id,
                from: { kind: 'material', materialId: material.id },
                to: null,
              })
            }
          >
            与当前版本比较
          </Button>
        )}
      </div>
      {review.error && !picking && <Problem failure={review.error} />}
      <div className="path line">
        <code>{material.path}</code>
        <IconButton
          label="在文件管理器中打开资料目录"
          icon="folder"
          onClick={() => open(target(null), 'reveal')}
        />
      </div>
      {detail.data && material.presence === 'present' && (
        <Files
          entries={detail.data.entries}
          truncated={detail.data.entriesTruncated}
          target={target}
          file={file}
          onFile={file => choose({ materialId: material.id, file })}
        />
      )}
      {picking && (
        <RevisionDialog
          title={material.state === 'confirmed' ? '重新关联' : '选择资料对应的版本'}
          view={view}
          tree={tree}
          previous={material.oid}
          busy={review.isPending}
          failure={review.error}
          onPick={commit => confirm(commit.oid)}
          onClose={() => {
            review.reset()
            setPicking(false)
          }}
        />
      )}
    </article>
  )
}

function Decisions(props: {
  material: MaterialView
  busy: boolean
  onDecide: (decision: ReviewDecision) => void
  onPick: () => void
}) {
  const { material, busy, onDecide, onPick } = props
  const { state, oid } = material
  if (state === 'ignored') {
    return (
      <Button busy={busy} onClick={() => onDecide({ kind: 'reopen' })}>
        恢复建议
      </Button>
    )
  }
  if (state === 'confirmed') {
    return (
      <>
        <Button busy={busy} onClick={onPick}>
          重新关联…
        </Button>
        <Button busy={busy} onClick={() => onDecide({ kind: 'reopen' })}>
          撤销确认
        </Button>
      </>
    )
  }
  return (
    <>
      {oid ? (
        <>
          <Button
            kind="primary"
            icon="check"
            busy={busy}
            onClick={() => onDecide({ kind: 'confirm', oid })}
          >
            确认关联
          </Button>
          <Button busy={busy} onClick={onPick}>
            选择其他版本…
          </Button>
        </>
      ) : (
        <Button kind="primary" busy={busy} onClick={onPick}>
          选择版本…
        </Button>
      )}
      <Button busy={busy} onClick={() => onDecide({ kind: 'ignore' })}>
        忽略建议
      </Button>
    </>
  )
}

/** 资料目录后来成了项目。用户做过的选择保留着，是否还要这条关联由用户决定。 */
function Registered({ now }: { now: RegisteredAs }) {
  const { openProject } = useNavigation()
  return (
    <div className="problem">
      <Icon name="warning" />
      <p>
        {now.worktree
          ? `这个目录现在是项目「${now.project}」的一个工作树。`
          : `这个目录现在也是项目「${now.project}」。`}
        原来的关联仍然保留，请核对是否还需要。
      </p>
      <div className="bar">
        <Button onClick={() => openProject(now.projectId)}>打开「{now.project}」</Button>
      </div>
    </div>
  )
}

/** 说明这条建议从哪里来。目录名只是线索，不能唯一确定时由用户选择。 */
function Evidence(props: {
  view: ProjectView
  detail: MaterialDetail
  busy: boolean
  onConfirm: (oid: string) => void
}) {
  const { view, detail, busy, onConfirm } = props
  const { material, commits, issue } = detail
  const same = view.materials.filter(
    other => other.id !== material.id && other.oid !== null && other.oid === material.oid,
  )
  const linked = commits.find(commit => commit.oid === material.oid)
  const undecided = material.state === 'candidate' && material.oid === null && commits.length > 0
  return (
    <div className="evidence">
      {linked && <CommitLine commit={linked} />}
      {issue ? <Problem failure={issue} /> : <p className="cap">{explain(detail)}</p>}
      {same.length > 0 && <p className="cap">同一提交还有 {same.length} 份资料，各自单独确认。</p>}
      {undecided &&
        commits.map(commit => (
          <div key={commit.oid} className="line">
            <CommitLine commit={commit} />
            <Button busy={busy} onClick={() => onConfirm(commit.oid)}>
              关联到 {commit.short}
            </Button>
          </div>
        ))}
    </div>
  )
}

function CommitLine({ commit }: { commit: CommitInfo }) {
  return (
    <p className="facts">
      <code>{commit.short}</code>
      <span>{commit.subject}</span>
      <span className="cap">
        <Time ms={commit.committedMs} />
      </span>
    </p>
  )
}

/** 手工添加的先说明来源，它不依赖目录名里的线索。 */
function explain(detail: MaterialDetail): string {
  const { manual, state, oid } = detail.material
  const clue = clueOf(detail)
  if (!manual) return clue ?? '目录名里没有这个项目的提交编号，沿用之前记下的版本。'
  if (state === 'confirmed') return `这份资料由你手工添加并选择了版本。${clue ?? ''}`
  return `这份资料由你手工添加${oid ? '' : '，还没有选择版本'}。${clue ?? ''}`
}

function clueOf({ material, hints, resolution }: MaterialDetail): string | null {
  const hint = hints[0]
  switch (resolution?.kind) {
    case undefined:
      return null
    case 'commit':
      if (resolution.oid !== material.oid && material.oid) {
        return `目录名里的 ${hint} 对应另一个提交${material.manual ? '' : '，现在的版本由你指定'}。`
      }
      return `目录名里的 ${hint} 在本地只对应这一个提交。`
    case 'missing':
      return `本地没有以 ${hint} 开头的提交。`
    case 'ambiguous':
      return `${hint} 在本地对应 ${resolution.objects} 个对象，不能自动选择。`
    case 'notCommit':
      return `本地以 ${hint} 开头的对象不是提交。`
    case 'severalHints':
      return `目录名里有几个可能的提交编号：${hints.join('、')}。`
  }
}

function Move({ view, material }: { view: ProjectView; material: MaterialView }) {
  const { api } = useSpace()
  const { say } = useNotice()
  const move = useMutation({
    mutationFn: async () => {
      const place = await api.pickPlace(`选择 ${material.folder} 现在的位置`)
      if (place) await api.relocateMaterial(view.project.id, material.id, place)
      return place
    },
    onSuccess: place => {
      if (place) say(`资料已改到 ${place.path}`)
    },
  })
  return (
    <div className="stack-tight">
      <p>这个目录不在原处。如果移动或改名了，可以指出新的位置，关联和书签会保留。</p>
      <div className="bar">
        <Button busy={move.isPending} onClick={() => move.mutate()}>
          选择新位置…
        </Button>
      </div>
      {move.error && <Problem failure={move.error} />}
    </div>
  )
}
