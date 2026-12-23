import { useInfiniteQuery } from '@tanstack/react-query'
import { useState } from 'react'
import { type ProjectPlace, useNavigation } from '../../app/navigation'
import { useHistory, useSpace } from '../../bridge/space'
import type {
  CommitInfo,
  Comparison,
  FileChange,
  Oid,
  ProjectView,
  Revision,
  WorktreeView,
} from '../../bridge/types'
import { Button, IconButton } from '../../components/Button'
import { Lines, Loading } from '../../components/bits'
import { count } from '../../components/format'
import { Problem } from '../../components/Problem'
import { type ChoiceGroup, choicesOf, revisionKey } from './choices'
import { LocalChangesPanel } from './LocalChangesPanel'
import { RevisionDialog } from './RevisionDialog'

/** 下拉列表里只放最近的提交，更早的通过查找选择。 */
const RECENT = 50
const FIND = 'find'

type Side = 'from' | 'to'

interface Props {
  view: ProjectView
  tree: WorktreeView | null
  place: ProjectPlace
}

export function CompareTab({ view, tree, place }: Props) {
  const { choose } = useNavigation()
  const [finding, setFinding] = useState<Side | null>(null)
  const [found, setFound] = useState<CommitInfo[]>([])
  const history = useHistory(view.project.id, tree?.id ?? null, RECENT)

  if (history.error) {
    return <Problem failure={history.error} retry={() => void history.refetch()} />
  }
  if (!history.data) return <Loading />
  if (history.data.length === 0) {
    return <p className="empty">这个工作树尚无提交，没有可以比较的版本。</p>
  }

  const previous = history.data[1]
  const from: Revision | null =
    place.from ?? (previous ? { kind: 'commit', oid: previous.oid } : null)
  const to: Revision | null = place.to ?? (tree ? { kind: 'worktree', worktreeId: tree.id } : null)
  const groups = choicesOf(view, history.data, found)
  const pick = (side: Side) => (revision: Revision | null) =>
    revision ? choose({ [side]: revision }) : setFinding(side)
  // 只要一端是工作树，就把它的本地改动另外列出来。
  const trees = [from, to].flatMap(revision =>
    revision?.kind === 'worktree' ? view.worktrees.filter(t => t.id === revision.worktreeId) : [],
  )

  return (
    <>
      <div className="sides">
        <Picker label="基准" value={from} groups={groups} onPick={pick('from')} />
        <IconButton
          label="互换两端"
          icon="swap"
          disabled={!from || !to}
          onClick={() => choose({ from: to, to: from })}
        />
        <Picker label="目标" value={to} groups={groups} onPick={pick('to')} />
      </div>
      {from && to ? (
        <Result key={`${revisionKey(from)} ${revisionKey(to)}`} view={view} from={from} to={to} />
      ) : (
        <p className="empty">这个工作树只有一个提交。请选择另一个版本作为基准。</p>
      )}
      <div className={trees.length > 1 ? 'columns' : undefined}>
        {trees.map(tree => (
          <LocalChangesPanel key={tree.id} view={view} tree={tree} />
        ))}
      </div>
      {finding && (
        <RevisionDialog
          title={finding === 'from' ? '选择基准版本' : '选择目标版本'}
          view={view}
          tree={tree}
          onPick={commit => {
            setFound(found => [...found.filter(other => other.oid !== commit.oid), commit])
            choose({ [finding]: { kind: 'commit', oid: commit.oid } })
            setFinding(null)
          }}
          onClose={() => setFinding(null)}
        />
      )}
    </>
  )
}

function Picker(props: {
  label: string
  value: Revision | null
  groups: ChoiceGroup[]
  /** 传回空表示要查找列表以外的提交。 */
  onPick: (revision: Revision | null) => void
}) {
  const { label, value, groups, onPick } = props
  const all = groups.flatMap(group => group.choices)
  const key = value ? revisionKey(value) : ''
  return (
    <label className="side">
      <span className="cap">{label}</span>
      <select
        value={key}
        onChange={event => {
          const choice = all.find(choice => choice.key === event.target.value)
          onPick(choice?.revision ?? null)
        }}
      >
        {!all.some(choice => choice.key === key) && (
          <option value={key}>
            {value?.kind === 'commit' ? value.oid.slice(0, 12) : '请选择'}
          </option>
        )}
        {groups.map(group => (
          <optgroup key={group.label} label={group.label}>
            {group.choices.map(choice => (
              <option key={choice.key} value={choice.key}>
                {choice.label}
              </option>
            ))}
          </optgroup>
        ))}
        <option value={FIND}>查找其他提交…</option>
      </select>
    </label>
  )
}

interface Cursor {
  from: Oid
  to: Oid
  offset: number
}

/** 两个已提交快照的差异。首页固定两端的提交，翻页时即使分支前进也还是同一次比较。 */
function Result({ view, from, to }: { view: ProjectView; from: Revision; to: Revision }) {
  const { space, api } = useSpace()
  const projectId = view.project.id
  const pages = useInfiniteQuery({
    queryKey: [space, 'project', projectId, 'compare', from, to],
    initialPageParam: null as Cursor | null,
    queryFn: ({ pageParam: at }) =>
      at === null
        ? api.compareRevisions(projectId, from, to, 0)
        : api.compareRevisions(
            projectId,
            { kind: 'commit', oid: at.from },
            { kind: 'commit', oid: at.to },
            at.offset,
          ),
    getNextPageParam: ({ from, to, next }): Cursor | null =>
      next === null ? null : { from: from.oid, to: to.oid, offset: next },
  })
  const first = pages.data?.pages[0]
  if (!first) {
    return pages.error ? (
      <Problem failure={pages.error} retry={() => void pages.refetch()} />
    ) : (
      <Loading>正在比较…</Loading>
    )
  }
  const { totals } = first
  const files = pages.data?.pages.flatMap(page => page.files) ?? []
  const same = first.from.oid === first.to.oid
  return (
    <section className="sheet">
      <div className="line">
        <h2>
          {same
            ? '提交内容相同'
            : totals.files === 0
              ? '文件内容相同'
              : `${count(totals.files)} 个文件发生变化`}
        </h2>
        {totals.files > 0 && <Lines lines={totals} />}
      </div>
      {totals.added + totals.deleted > 0 && (
        <div className="stripe" aria-hidden="true">
          <i style={{ flexGrow: totals.added }} />
          <i style={{ flexGrow: totals.deleted }} />
        </div>
      )}
      <p className="cap facts">
        <span>
          提交快照比较 · <code>{first.from.short}</code> → <code>{first.to.short}</code>
        </span>
        {!same && <span>{distance(first)}</span>}
        <span>不含未提交的改动</span>
      </p>
      <FileRows files={files} />
      {pages.hasNextPage && (
        <div className="bar">
          <Button busy={pages.isFetchingNextPage} onClick={() => void pages.fetchNextPage()}>
            继续列出（还有 {count(totals.files - files.length)} 个）
          </Button>
        </div>
      )}
      {pages.isFetchNextPageError && <Problem failure={pages.error} />}
    </section>
  )
}

function distance({ ahead, behind }: Comparison): string {
  if (behind === 0) return `目标多 ${count(ahead)} 个提交`
  if (ahead === 0) return `目标少 ${count(behind)} 个提交`
  return `两者已分叉：基准独有 ${count(behind)} 个提交，目标独有 ${count(ahead)} 个`
}

function FileRows({ files }: { files: FileChange[] }) {
  if (files.length === 0) return null
  return (
    <ul className="rows">
      {files.map(file => (
        <li key={file.path} className="row">
          <code className="grow">
            {file.oldPath && <span className="cap">{file.oldPath} → </span>}
            {file.path}
          </code>
          <Lines lines={file.lines} />
        </li>
      ))}
    </ul>
  )
}
