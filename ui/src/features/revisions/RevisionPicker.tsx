import { useQuery } from '@tanstack/react-query'
import { useDeferredValue, useId, useState } from 'react'
import { useHistory, useSpace } from '../../bridge/space'
import type { CommitInfo, ProjectView, RevisionMatches, WorktreeView } from '../../bridge/types'
import { Loading, Time } from '../../components/bits'
import { count } from '../../components/format'
import { Problem } from '../../components/Problem'

const LISTED = 200
/** 短于 4 位的前缀几乎总有歧义，Git 也不接受。 */
const PREFIX = /^[0-9a-f]{4,64}$/i

interface Props {
  view: ProjectView
  tree: WorktreeView | null
  value: CommitInfo | null
  onChange: (commit: CommitInfo) => void
}

/** 从历史里挑一个提交，或输入编号查找。编号有歧义时列出全部可能，不自动选择。 */
export function RevisionPicker({ view, tree, value, onChange }: Props) {
  const { space, api } = useSpace()
  const projectId = view.project.id
  const group = useId()
  const [text, setText] = useState('')
  const wanted = useDeferredValue(text.trim())
  const history = useHistory(projectId, tree?.id ?? null, LISTED)
  const byNumber = PREFIX.test(wanted)
  const matches = useQuery({
    queryKey: [space, 'project', projectId, 'resolve', wanted],
    queryFn: () => api.resolveRevision(projectId, wanted),
    enabled: byNumber,
  })

  const found = byNumber ? (matches.data?.commits ?? []) : []
  const listed = (history.data ?? []).filter(
    commit =>
      !found.some(other => other.oid === commit.oid) &&
      (commit.subject.toLowerCase().includes(wanted.toLowerCase()) ||
        commit.oid.startsWith(wanted.toLowerCase())),
  )
  const commits = [...found, ...listed]
  const failure = matches.error ?? history.error
  return (
    <div className="picker">
      <label className="field">
        版本
        <input
          data-focus
          type="search"
          placeholder="输入提交说明或编号"
          value={text}
          onChange={event => setText(event.target.value)}
        />
      </label>
      {byNumber && matches.data && <p className="cap">{describe(matches.data, wanted)}</p>}
      {failure && <Problem failure={failure} />}
      {history.isPending && <Loading />}
      <div className="commits" role="radiogroup" aria-label="提交">
        {commits.map(commit => (
          <label key={commit.oid} className="commit">
            <input
              type="radio"
              name={group}
              checked={commit.oid === value?.oid}
              onChange={() => onChange(commit)}
            />
            <code>{commit.short}</code>
            <span className="grow">{commit.subject}</span>
            <span className="cap">
              <Time ms={commit.committedMs} />
            </span>
          </label>
        ))}
        {history.data && commits.length === 0 && !matches.isFetching && (
          <p className="cap">没有符合的提交。</p>
        )}
      </div>
      {history.data?.length === LISTED && (
        <p className="cap">只列出最近 {count(LISTED)} 个提交，更早的请输入编号查找。</p>
      )}
    </div>
  )
}

function describe({ resolution, commits }: RevisionMatches, text: string): string {
  switch (resolution.kind) {
    case 'commit':
      return `${text} 在本地只对应一个提交。`
    case 'ambiguous':
      return commits.length > 0
        ? `${text} 对应 ${resolution.objects} 个本地对象，请选择其中一个提交。`
        : `${text} 对应几个本地对象，但都不是提交。`
    case 'notCommit':
      return `本地以 ${text} 开头的对象不是提交。`
    default:
      return `本地没有以 ${text} 开头的提交。`
  }
}
