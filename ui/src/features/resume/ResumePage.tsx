import { useMutation, useQuery } from '@tanstack/react-query'
import type { ReactNode } from 'react'
import { type ProjectPlace, useNavigation } from '../../app/navigation'
import { useNotice, useOpen } from '../../app/notice'
import { useSpace } from '../../bridge/space'
import type {
  BookmarkId,
  DirectoryCheck,
  MaterialCheck,
  ResumePlan,
  TaskCheck,
  VersionCheck,
} from '../../bridge/types'
import { Button } from '../../components/Button'
import { Loading, Tag, Time, type Tone } from '../../components/bits'
import { count, shortOid } from '../../components/format'
import { Problem } from '../../components/Problem'
import { useAddRoot } from '../projects/scans'

/** 恢复之前逐项核对保存值与现值。这里只展示，打开什么由用户逐一决定。 */
export function ResumePage({ bookmarkId }: { bookmarkId: BookmarkId }) {
  const { space, api } = useSpace()
  const { go } = useNavigation()
  const plan = useQuery({
    queryKey: [space, 'resume', bookmarkId],
    queryFn: () => api.previewResume(bookmarkId),
    refetchOnWindowFocus: 'always',
  })
  if (plan.data) return <Plan plan={plan.data} />
  if (!plan.error) return <Loading>正在核对书签…</Loading>
  return (
    <Problem failure={plan.error} retry={() => void plan.refetch()}>
      <Button onClick={() => go({ page: 'home' })}>回到首页</Button>
    </Problem>
  )
}

function Plan({ plan }: { plan: ResumePlan }) {
  const { api } = useSpace()
  const { go, openProject } = useNavigation()
  const { say } = useNotice()
  const open = useOpen()
  const add = useAddRoot()
  const { bookmark, directory, version, material, task } = plan
  const { projectId, worktreeId } = bookmark
  const remove = useMutation({
    mutationFn: () => api.deleteBookmark(bookmark.id),
    onSuccess: () => say('已删除书签'),
  })
  const present = directory.presence === 'present'
  const place: Partial<ProjectPlace> = {
    tab: bookmark.materialId ? 'materials' : task ? 'tasks' : 'changes',
    worktreeId,
    taskId: bookmark.taskId,
    materialId: bookmark.materialId,
    file: material?.filePresent ? bookmark.file : null,
    from: null,
    to: null,
    bookmarkId: bookmark.id,
  }
  return (
    <>
      <header>
        <p className="cap facts">
          <span>{plan.project}</span>
          <span>
            <Time ms={bookmark.savedMs} />
            保存
          </span>
        </p>
        <h1>{bookmark.note || '没有写下一步'}</h1>
      </header>
      <ul className="checks">
        <Check title="工作目录" {...directoryState(directory)}>
          {directory.outside && (
            <Button icon="plus" busy={add.isPending} onClick={() => add.mutate()}>
              添加工作区
            </Button>
          )}
        </Check>
        <Check title="代码版本" {...versionState(version)}>
          {version.kind === 'changed' && (
            <Button
              icon="compare"
              onClick={() =>
                openProject(projectId, {
                  ...place,
                  tab: 'compare',
                  from: { kind: 'commit', oid: version.from.oid },
                })
              }
            >
              看看变了什么
            </Button>
          )}
        </Check>
        {material && <Check title="关联资料" {...materialState(material, bookmark.file)} />}
        {task && (
          <Check title="任务" {...taskState(task)}>
            <Button
              icon="terminal"
              onClick={() => openProject(projectId, { ...place, tab: 'tasks' })}
            >
              查看任务
            </Button>
          </Check>
        )}
      </ul>
      <div className="bar">
        <Button kind="primary" icon="here" onClick={() => openProject(projectId, place)}>
          {present ? '回到这个位置' : '查看项目'}
        </Button>
        <Button
          icon="code"
          disabled={!present}
          onClick={() =>
            open(
              worktreeId
                ? { kind: 'worktree', projectId, worktreeId, file: null }
                : { kind: 'project', projectId, file: null },
              'edit',
            )
          }
        >
          用编辑器打开目录
        </Button>
        <Button
          busy={remove.isPending}
          // 等待期间已经去了别处时，留在那里。
          onClick={() => remove.mutate(undefined, { onSuccess: () => go({ page: 'home' }) })}
        >
          删除书签
        </Button>
      </div>
      <p className="cap">恢复只会打开位置。不会切换分支、修改文件或启动任何程序。</p>
      {add.error && <Problem failure={add.error} />}
      {remove.error && <Problem failure={remove.error} />}
    </>
  )
}

interface State {
  tone: Tone
  label: string
  detail: ReactNode
}

function Check({
  title,
  tone,
  label,
  detail,
  children,
}: State & {
  title: string
  children?: ReactNode
}) {
  return (
    <li className="sheet">
      <div className="line">
        <h2>{title}</h2>
        <Tag tone={tone}>{label}</Tag>
      </div>
      <div>{detail}</div>
      {children && <div className="bar">{children}</div>}
    </li>
  )
}

function directoryState({ saved, current, presence, outside }: DirectoryCheck): State {
  const path = <code>{current}</code>
  if (outside) {
    return {
      tone: 'warn',
      label: '在工作区之外',
      detail: (
        <>
          {path}
          <p className="cap">
            书签会一直保留。把这个目录或它的上级目录添加为工作区之后，就能从这里继续。
          </p>
        </>
      ),
    }
  }
  if (presence === 'missing') return { tone: 'no', label: '找不到目录', detail: path }
  if (presence === 'unknown') return { tone: 'warn', label: '暂时读不到', detail: path }
  if (saved !== current) {
    return { tone: 'warn', label: '位置已改变', detail: <Pair saved={saved} current={current} /> }
  }
  return { tone: 'yes', label: '可以打开', detail: path }
}

function versionState(version: VersionCheck): State {
  switch (version.kind) {
    case 'notRecorded':
      return { tone: 'strong', label: '没有版本', detail: '保存时没有可以记录的提交。' }
    case 'same':
      return {
        tone: 'yes',
        label: '没有变化',
        detail: (
          <>
            <code>{version.commit.short}</code> {version.commit.subject}
          </>
        ),
      }
    case 'changed':
      return {
        tone: 'warn',
        label: '版本已变',
        detail: (
          <>
            <Pair
              saved={`${version.from.short} ${version.from.subject}`}
              current={`${version.to.short} ${version.to.subject}`}
            />
            <p className="cap">
              {distance(version.ahead, version.behind)}，
              {version.files === 0 ? '文件内容相同' : `${count(version.files)} 个文件不同`}。
            </p>
          </>
        ),
      }
    case 'lost':
      return {
        tone: 'no',
        label: '找不到原来的提交',
        detail: (
          <Pair
            saved={shortOid(version.oid)}
            current={version.current ? version.current.short : '尚无提交'}
          />
        ),
      }
    case 'unknown':
      return { tone: 'warn', label: '无法核对', detail: version.reason.message }
  }
}

function distance(ahead: number, behind: number): string {
  if (behind === 0) return `比保存时多 ${count(ahead)} 个提交`
  if (ahead === 0) return `比保存时少 ${count(behind)} 个提交`
  return `历史有分叉：现在独有 ${count(ahead)} 个提交，保存时独有 ${count(behind)} 个`
}

function materialState(material: MaterialCheck, file: string | null): State {
  const { savedPath, currentPath, presence, state, savedOid, currentOid, filePresent } = material
  const path = <code>{currentPath}</code>
  if (presence === 'missing') return { tone: 'no', label: '找不到资料', detail: path }
  if (presence === 'unknown') return { tone: 'warn', label: '暂时读不到', detail: path }
  if (filePresent === false) {
    return {
      tone: 'warn',
      label: '文件已不在',
      detail: (
        <>
          {path} 里没有 {file}
        </>
      ),
    }
  }
  if (state === 'ignored') return { tone: 'warn', label: '已被忽略', detail: path }
  if (savedOid !== currentOid) {
    const name = (oid: string | null) => (oid ? shortOid(oid) : '没有版本')
    return {
      tone: 'warn',
      label: '关联的版本已改',
      detail: <Pair saved={name(savedOid)} current={name(currentOid)} />,
    }
  }
  if (savedPath !== currentPath) {
    return {
      tone: 'warn',
      label: '位置已改变',
      detail: <Pair saved={savedPath} current={currentPath} />,
    }
  }
  return {
    tone: 'yes',
    label: state === 'confirmed' ? '已确认' : '可以打开',
    detail: (
      <span className="facts">
        {file && <span>{file}</span>}
        {path}
      </span>
    ),
  }
}

function taskState({ name, savedRevision, currentRevision, moved }: TaskCheck): State {
  if (moved) {
    return { tone: 'warn', label: '目录已改', detail: `${name} 现在绑定到另一个目录。` }
  }
  if (savedRevision !== currentRevision) {
    return {
      tone: 'warn',
      label: '内容已改',
      detail: `${name} 在保存之后改过，从第 ${savedRevision} 版到第 ${currentRevision} 版。`,
    }
  }
  return { tone: 'yes', label: '没有变化', detail: name }
}

function Pair({ saved, current }: { saved: string; current: string }) {
  return (
    <dl className="pairs">
      <dt>保存时</dt>
      <dd>
        <code>{saved}</code>
      </dd>
      <dt>现在</dt>
      <dd>
        <code>{current}</code>
      </dd>
    </dl>
  )
}
