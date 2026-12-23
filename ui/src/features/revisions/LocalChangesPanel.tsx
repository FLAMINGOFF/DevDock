import { type ReactNode, useId } from 'react'
import { useOpen } from '../../app/notice'
import { useLocalChanges } from '../../bridge/space'
import type {
  ChangeKind,
  LocalChange,
  LocalFile,
  OpenTarget,
  ProjectView,
  WorktreeView,
} from '../../bridge/types'
import { IconButton } from '../../components/Button'
import { Lines, Loading, Tag, Time } from '../../components/bits'
import { baseName, count } from '../../components/format'
import { Problem } from '../../components/Problem'
import { Summary } from '../projects/Worktrees'

const KINDS: Record<ChangeKind, string> = {
  modified: '修改',
  typeChanged: '类型变化',
  added: '新增',
  deleted: '删除',
  renamed: '改名',
  copied: '复制',
}

/** 一个工作树里还没有提交的改动。暂存与未暂存分别比较，不合并。 */
export function LocalChangesPanel({ view, tree }: { view: ProjectView; tree: WorktreeView }) {
  const changes = useLocalChanges(view.project.id, tree.id)
  const { data, error } = changes
  const files = data?.files ?? []
  const name = view.worktrees.length > 1 ? `${baseName(tree.path)} 的本地改动` : '本地改动'
  const heading = useId()
  const target = (file: string): OpenTarget => ({
    kind: 'worktree',
    projectId: view.project.id,
    worktreeId: tree.id,
    file,
  })
  return (
    <section className="sheet" aria-labelledby={heading}>
      <div className="line">
        <h2 id={heading}>{name}</h2>
        {data && <Summary summary={data.summary} />}
      </div>
      <p className="cap facts">
        <code>{tree.path}</code>
        {data && (
          <span>
            <Time ms={data.checkedMs} />
            核对
          </span>
        )}
      </p>
      {error && <Problem failure={error} retry={() => void changes.refetch()} />}
      {changes.isPending && <Loading />}
      <Section title="有冲突" files={files.filter(file => file.conflicted)}>
        {file => <Row key={file.path} file={file} target={target(file.path)} />}
      </Section>
      <Section
        title="已暂存"
        note="暂存区与最近一次提交相比"
        files={files.filter(file => file.staged)}
      >
        {file => (
          <Row key={file.path} file={file} change={file.staged} target={target(file.path)} />
        )}
      </Section>
      <Section
        title="未暂存"
        note="磁盘上的文件与暂存区相比"
        files={files.filter(file => file.unstaged)}
      >
        {file => (
          <Row key={file.path} file={file} change={file.unstaged} target={target(file.path)} />
        )}
      </Section>
      <Section
        title="未跟踪"
        note="只列出路径"
        files={files.filter(file => file.untracked && !file.folder)}
      >
        {file => <Row key={file.path} file={file} target={target(file.path)} />}
      </Section>
      <Section
        title="未跟踪的目录"
        note="里面的文件没有逐个列出，数量不清楚"
        files={files.filter(file => file.untracked && file.folder)}
      >
        {file => <Row key={file.path} file={file} target={target(file.path)} />}
      </Section>
      {data?.truncated && <p className="cap">改动较多，只列出前 {count(files.length)} 项。</p>}
    </section>
  )
}

function Section(props: {
  title: string
  note?: string
  files: LocalFile[]
  children: (file: LocalFile) => ReactNode
}) {
  const { title, note, files, children } = props
  if (files.length === 0) return null
  return (
    <div>
      <h3 className="facts">
        {title} {count(files.length)}
        {note && <span className="cap">{note}</span>}
      </h3>
      <ul className="rows">{files.map(children)}</ul>
    </div>
  )
}

function Row(props: { file: LocalFile; change?: LocalChange | null; target: OpenTarget }) {
  const { file, change, target } = props
  const open = useOpen()
  // 已经删除的文件没有可以定位的位置。从暂存区移除、但还留在磁盘上的文件同时是未跟踪的。
  const deleted = file.unstaged?.kind === 'deleted' || file.staged?.kind === 'deleted'
  const present = file.untracked || !deleted
  return (
    <li className="row">
      {change && <Tag>{KINDS[change.kind]}</Tag>}
      <code className="grow">
        {file.oldPath && <span className="cap">{file.oldPath} → </span>}
        {file.path}
      </code>
      {change?.lines && <Lines lines={change.lines} />}
      {present && (
        <IconButton
          label={`在文件管理器中显示 ${file.path}`}
          icon="folder"
          onClick={() => open(target, 'reveal')}
        />
      )}
      {present && !file.folder && (
        <IconButton
          label={`用编辑器打开 ${file.path}`}
          icon="code"
          onClick={() => open(target, 'edit')}
        />
      )}
    </li>
  )
}
