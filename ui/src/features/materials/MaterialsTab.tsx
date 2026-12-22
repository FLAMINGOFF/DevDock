import { useMutation } from '@tanstack/react-query'
import { useState } from 'react'
import { type ProjectPlace, useNavigation } from '../../app/navigation'
import { useSpace } from '../../bridge/space'
import type {
  CommitInfo,
  MaterialView,
  Oid,
  Place,
  ProjectView,
  WorktreeView,
} from '../../bridge/types'
import { Button } from '../../components/Button'
import { Tag, Time } from '../../components/bits'
import { count, shortOid } from '../../components/format'
import { Icon } from '../../components/Icon'
import { Problem } from '../../components/Problem'
import { AttachDialog } from './AttachDialog'
import { MaterialSheet } from './MaterialSheet'

type Filter = 'all' | 'current' | 'pending' | 'ignored'

const FILTERS: [Filter, string][] = [
  ['all', '全部'],
  ['current', '当前版本'],
  ['pending', '待确认'],
  ['ignored', '已忽略'],
]

interface Props {
  view: ProjectView
  tree: WorktreeView | null
  place: ProjectPlace
}

export function MaterialsTab({ view, tree, place }: Props) {
  const { choose } = useNavigation()
  const [filter, setFilter] = useState<Filter>('all')
  const head = tree?.head ?? null
  const shown = view.materials.filter(material => passes(filter, material, head))
  // 用户明确选中的资料始终显示，即使处理之后已经不在当前筛选里。
  const selected =
    view.materials.find(material => material.id === place.materialId) ?? shown[0] ?? null
  return (
    <>
      <div className="line">
        <fieldset className="filters">
          <legend className="hidden">筛选资料</legend>
          {FILTERS.map(([value, name]) => {
            const size = view.materials.filter(item => passes(value, item, head)).length
            return (
              <button
                key={value}
                type="button"
                aria-pressed={filter === value}
                onClick={() => {
                  setFilter(value)
                  choose({ materialId: null, file: null })
                }}
              >
                {name} {count(size)}
              </button>
            )
          })}
        </fieldset>
        <Attach view={view} tree={tree} />
      </div>
      {selected === null ? (
        <Empty filter={filter} view={view} />
      ) : (
        <div className="split">
          <div className="entries">
            {groups(shown).map(group => (
              <Group
                key={group.oid ?? ''}
                {...group}
                commit={view.commits.find(commit => commit.oid === group.oid)}
                head={head}
                selected={selected.id}
              />
            ))}
          </div>
          <MaterialSheet
            key={selected.id}
            view={view}
            tree={tree}
            material={selected}
            chosen={selected.id === place.materialId}
            file={place.file}
            next={neighbour(shown, selected)}
          />
        </div>
      )}
    </>
  )
}

function passes(filter: Filter, material: MaterialView, head: Oid | null): boolean {
  switch (filter) {
    case 'all':
      return material.state !== 'ignored'
    case 'current':
      return material.state !== 'ignored' && material.oid !== null && material.oid === head
    case 'pending':
      return material.state === 'candidate'
    case 'ignored':
      return material.state === 'ignored'
  }
}

/** 核心已经按提交排好顺序，这里只把相邻的同一提交归到一起。 */
function groups(materials: MaterialView[]): { oid: Oid | null; items: MaterialView[] }[] {
  const groups: { oid: Oid | null; items: MaterialView[] }[] = []
  for (const material of materials) {
    const last = groups.at(-1)
    if (last && last.oid === material.oid) last.items.push(material)
    else groups.push({ oid: material.oid, items: [material] })
  }
  return groups
}

function neighbour(materials: MaterialView[], { id }: MaterialView): MaterialView | null {
  const index = materials.findIndex(material => material.id === id)
  return materials[index + 1] ?? materials[index - 1] ?? null
}

function Group(props: {
  oid: Oid | null
  items: MaterialView[]
  commit: CommitInfo | undefined
  head: Oid | null
  selected: string
}) {
  const { oid, items, commit, head, selected } = props
  const { choose } = useNavigation()
  return (
    <section>
      <h3 className="cap facts">
        {oid === null ? (
          '没有对应的本地提交'
        ) : (
          <>
            <code>{commit?.short ?? shortOid(oid)}</code>
            {oid === head && <Tag tone="yes">当前版本</Tag>}
            {commit ? (
              <>
                <span className="clip">{commit.subject}</span>
                <Time ms={commit.committedMs} />
              </>
            ) : (
              <span className="warn">本地已找不到这个提交</span>
            )}
          </>
        )}
      </h3>
      {items.map(material => (
        <button
          key={material.id}
          type="button"
          className="entry"
          aria-pressed={material.id === selected}
          onClick={() => choose({ materialId: material.id, file: null })}
        >
          <Icon name="folder" />
          <span className="grow">
            <b>{material.title ?? material.folder}</b>
            <span className="cap facts">
              {material.title && <span>{material.folder}</span>}
              <StateTag material={material} />
            </span>
          </span>
          <Icon name="arrow" />
        </button>
      ))}
    </section>
  )
}

export function StateTag({ material }: { material: MaterialView }) {
  if (material.presence === 'missing') return <Tag tone="warn">找不到目录</Tag>
  if (material.state === 'confirmed') return <Tag tone="yes">已确认</Tag>
  if (material.state === 'ignored') return <Tag>已忽略</Tag>
  return material.oid ? <Tag tone="strong">待确认</Tag> : <Tag tone="warn">未解析</Tag>
}

function Empty({ filter, view }: { filter: Filter; view: ProjectView }) {
  const name = FILTERS.find(([value]) => value === filter)?.[1]
  return (
    <p className="empty">
      {filter === 'all'
        ? `没有找到带提交编号的资料目录。DevDock 会匹配 ${view.project.folder} 旁边形如「${view.project.folder}-review-提交编号」的目录，也可以手工添加任意目录。`
        : `没有「${name}」的资料。`}
    </p>
  )
}

/** 名称里没有提交编号的目录，由用户指出位置和版本。 */
function Attach({ view, tree }: { view: ProjectView; tree: WorktreeView | null }) {
  const { api } = useSpace()
  const [place, setPlace] = useState<Place | null>(null)
  const pick = useMutation({
    mutationFn: () => api.pickPlace('选择资料所在的目录'),
    onSuccess: setPlace,
  })
  return (
    <>
      <Button icon="plus" busy={pick.isPending} onClick={() => pick.mutate()}>
        添加资料…
      </Button>
      {pick.error && <Problem failure={pick.error} />}
      {place && (
        <AttachDialog view={view} tree={tree} place={place} onClose={() => setPlace(null)} />
      )}
    </>
  )
}
