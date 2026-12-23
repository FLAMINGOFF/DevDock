import { keepPreviousData, useQuery } from '@tanstack/react-query'
import { type KeyboardEvent, useDeferredValue, useEffect, useId, useRef, useState } from 'react'
import { useNavigation } from '../../app/navigation'
import { useSpace } from '../../bridge/space'
import type { HitKind, SearchHit } from '../../bridge/types'
import { Tag } from '../../components/bits'
import { Icon } from '../../components/Icon'

const KINDS: Record<HitKind, string> = {
  project: '项目',
  worktree: '工作树',
  material: '资料',
  file: '文件',
}

/** 按项目名、分支、提交编号或资料文件名查找。Ctrl+K 直接跳到这里。 */
export function SearchBox() {
  const { space, api } = useSpace()
  const { openProject } = useNavigation()
  const input = useRef<HTMLInputElement>(null)
  const list = useId()
  const [text, setText] = useState('')
  const [open, setOpen] = useState(false)
  const [active, setActive] = useState(0)
  const wanted = useDeferredValue(text.trim())
  const results = useQuery({
    queryKey: [space, 'search', wanted],
    queryFn: () => api.search(wanted),
    enabled: wanted !== '',
    placeholderData: keepPreviousData,
  })
  const hits = wanted === '' ? [] : (results.data?.hits ?? [])
  const shown = open && wanted !== ''
  // 新的结果到达之前继续显示上一次的，免得列表闪动，但那些不是现在要找的，不能选。
  const settled = wanted === text.trim() && results.data !== undefined && !results.isPlaceholderData
  // 重新查找之后，结果可能比原来少。
  const index = Math.min(active, hits.length - 1)
  const selected = shown && settled ? hits[index] : undefined

  useEffect(() => {
    const onKey = (event: globalThis.KeyboardEvent) => {
      if (event.ctrlKey && event.key.toLowerCase() === 'k') {
        event.preventDefault()
        input.current?.focus()
        input.current?.select()
      }
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [])

  const pick = (hit: SearchHit) => {
    setOpen(false)
    setText('')
    openProject(hit.projectId, {
      ...(hit.worktreeId && { worktreeId: hit.worktreeId }),
      ...(hit.materialId && {
        tab: 'materials' as const,
        materialId: hit.materialId,
        file: hit.kind === 'file' ? hit.title : null,
      }),
    })
  }
  const onKeyDown = (event: KeyboardEvent) => {
    // 这时的按键在操作输入法的候选词。
    if (event.nativeEvent.isComposing) return
    if (event.key === 'Escape') setOpen(false)
    if (event.key === 'Enter' && selected) pick(selected)
    const step = { ArrowDown: 1, ArrowUp: -1 }[event.key]
    if (!step || hits.length === 0) return
    event.preventDefault()
    if (!shown) setOpen(true)
    else if (settled) setActive((index + step + hits.length) % hits.length)
  }
  return (
    <search
      className="search"
      onBlur={event => {
        if (!event.currentTarget.contains(event.relatedTarget)) setOpen(false)
      }}
    >
      <Icon name="search" />
      <input
        ref={input}
        type="search"
        role="combobox"
        aria-label="搜索"
        aria-expanded={shown}
        aria-controls={list}
        aria-activedescendant={selected && `${list}-${index}`}
        placeholder="搜索项目、分支、提交编号或资料"
        value={text}
        onChange={event => {
          setText(event.target.value)
          setActive(0)
          setOpen(true)
        }}
        onFocus={() => setOpen(true)}
        onClick={() => setOpen(true)}
        onKeyDown={onKeyDown}
      />
      {shown && (
        <div className="hits">
          <div id={list} role="listbox" aria-label="搜索结果" aria-busy={!settled}>
            {hits.map((hit, order) => (
              <button
                // 同一个位置可能因名称和版本各命中一次，用顺序区分。
                key={order}
                id={`${list}-${order}`}
                type="button"
                role="option"
                tabIndex={-1}
                aria-selected={hit === selected}
                aria-disabled={!settled}
                className="hit"
                onClick={() => settled && pick(hit)}
              >
                <Tag>{KINDS[hit.kind]}</Tag>
                <span className="grow">
                  <b>{hit.title}</b>
                  <span className="cap clip">
                    {hit.kind === 'project' ? hit.detail : `${hit.project} · ${hit.detail}`}
                  </span>
                </span>
              </button>
            ))}
          </div>
          {!settled && !results.error && <p className="cap waiting">正在查找…</p>}
          {settled && hits.length === 0 && <p className="cap">没有找到。</p>}
          {settled && results.data.incomplete && (
            <p className="cap">结果可能不完整：文件名索引还在建立，或内容超出上限。</p>
          )}
          {results.error && <p className="cap warn">{results.error.message}</p>}
        </div>
      )}
    </search>
  )
}
