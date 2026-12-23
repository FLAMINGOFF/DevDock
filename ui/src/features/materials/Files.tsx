import { useQuery } from '@tanstack/react-query'
import { useEffect, useRef } from 'react'
import { useOpen } from '../../app/notice'
import { useSpace } from '../../bridge/space'
import type { FolderEntry, OpenTarget } from '../../bridge/types'
import { Button, IconButton } from '../../components/Button'
import { Loading, Time } from '../../components/bits'
import { count, fileSize } from '../../components/format'
import { Icon, type IconName } from '../../components/Icon'
import { Problem } from '../../components/Problem'

const ICONS: Record<FolderEntry['kind'], IconName> = {
  file: 'file',
  folder: 'folder',
  link: 'arrow',
}

interface Props {
  entries: FolderEntry[]
  truncated: boolean
  target: (file: string) => OpenTarget
  /** 正在预览的文件。 */
  file: string | null
  onFile: (file: string | null) => void
}

/** 目录第一层的内容。文本可以预览，其他文件只能在文件管理器中定位。 */
export function Files({ entries, truncated, target, file, onFile }: Props) {
  const open = useOpen()
  if (entries.length === 0) return <p className="cap">这个目录是空的。</p>
  return (
    <>
      <ul className="files">
        {entries.map(entry => (
          <li key={entry.name} className="file">
            <Icon name={ICONS[entry.kind]} />
            {entry.text ? (
              <button
                type="button"
                className="link grow"
                aria-expanded={entry.name === file}
                onClick={() => onFile(entry.name === file ? null : entry.name)}
              >
                {entry.name}
              </button>
            ) : (
              <span className="grow">{entry.name}</span>
            )}
            <span className="cap facts">
              {entry.kind === 'file' && <span>{fileSize(entry.size)}</span>}
              {entry.modifiedMs !== null && <Time ms={entry.modifiedMs} />}
            </span>
            <IconButton
              label={`在文件管理器中显示 ${entry.name}`}
              icon="folder"
              onClick={() => open(target(entry.name), 'reveal')}
            />
          </li>
        ))}
      </ul>
      {truncated && <p className="cap">内容较多，只列出前 {count(entries.length)} 项。</p>}
      {file !== null && (
        <Preview key={file} name={file} target={target(file)} onClose={() => onFile(null)} />
      )}
    </>
  )
}

/** 纯文本预览。内容只按文字显示，不渲染标记，也不加载链接。 */
function Preview(props: { name: string; target: OpenTarget; onClose: () => void }) {
  const { name, target, onClose } = props
  const { space, api } = useSpace()
  const open = useOpen()
  const preview = useQuery({
    queryKey: [space, 'project', target.projectId, 'preview', target],
    queryFn: () => api.previewFile(target),
  })
  const section = useRef<HTMLElement>(null)
  const loaded = !preview.isPending
  // 预览在文件列表下面，窗口不高时会落在看不见的地方。
  useEffect(() => {
    if (loaded) section.current?.scrollIntoView({ block: 'nearest' })
  }, [loaded])
  return (
    <section ref={section} className="preview" aria-label={`预览 ${name}`}>
      <div className="line">
        <b>{name}</b>
        <div className="bar">
          <Button icon="code" onClick={() => open(target, 'edit')}>
            用编辑器打开
          </Button>
          <IconButton label="关闭预览" icon="close" onClick={onClose} />
        </div>
      </div>
      {preview.isPending && <Loading />}
      {preview.error && <Problem failure={preview.error} />}
      {preview.data && (
        <>
          {/* biome-ignore lint/a11y/noNoninteractiveTabindex: 内容会滚动，需要能用键盘到达 */}
          <pre tabIndex={0}>{preview.data.text}</pre>
          <p className="cap">
            {preview.data.encoding}
            {preview.data.truncated && ` · 文件共 ${fileSize(preview.data.size)}，只显示开头`}
          </p>
        </>
      )}
    </section>
  )
}
