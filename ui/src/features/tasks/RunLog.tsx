import { memo, useLayoutEffect, useRef, useState } from 'react'
import type { LogLine } from '../../bridge/types'
import { Button } from '../../components/Button'
import { count } from '../../components/format'
import { Problem } from '../../components/Problem'
import type { Output, Row } from './follow'

/** 离底部这么近就算在看最新的内容。 */
const NEAR = 24
/** 跟随正在运行的任务时只显示末尾这些行，输出再快，每次要更新的也不多。 */
const TAIL = 200

/** 近期输出，按纯文本显示。停在底部时跟随最新内容，向上翻看时停住，不会被新的输出挤走。 */
export function RunLog({ output, live }: { output: Output; live: boolean }) {
  const box = useRef<HTMLDivElement>(null)
  const position = useRef(0)
  /** 到末尾的距离。开始翻看时要补上前面的行，靠它找回原来的位置。 */
  const below = useRef(0)
  const [held, setHeld] = useState<Output | null>(null)
  const { rows, open, dropped } = held ?? output
  const hidden = live && !held ? Math.max(0, rows.length - TAIL) : 0
  // 每来一批新内容都要滚动一次。
  useLayoutEffect(() => {
    if (!box.current) return
    box.current.scrollTop = box.current.scrollHeight - (held ? below.current : 0)
  }, [rows, open, hidden, held])

  const onScroll = () => {
    if (!box.current) return
    const { scrollTop, scrollHeight, clientHeight } = box.current
    below.current = scrollHeight - scrollTop
    // 内容变多也会离开底部，只有向上移动才是用户在翻看。
    if (below.current - clientHeight <= NEAR) setHeld(null)
    else if (scrollTop < position.current) setHeld(held => held ?? output)
    position.current = scrollTop
  }
  const empty = rows.length === 0 && open.length === 0
  return (
    <div className="log">
      {/* biome-ignore lint/a11y/noNoninteractiveTabindex: 内容会滚动，需要能用键盘到达 */}
      <div ref={box} role="log" aria-label="输出" aria-live="off" tabIndex={0} onScroll={onScroll}>
        {dropped > 0 && hidden === 0 && <p className="cap">开头的 {count(dropped)} 行已不再保留</p>}
        {rows.slice(hidden).map(row => (
          <LogRow key={`${row.seq}${'missed' in row ? '-gap' : ''}`} row={row} />
        ))}
        {open.map(line => (
          <Line key={line.stream} line={line} />
        ))}
        {empty && <p className="cap">{output.finished ? '没有输出' : '还没有输出'}</p>}
      </div>
      {held && (
        <Button icon="arrow" onClick={() => setHeld(null)}>
          回到最新
        </Button>
      )}
      {output.failure && <Problem failure={output.failure} />}
    </div>
  )
}

const LogRow = memo(function LogRow({ row }: { row: Row }) {
  if (!('missed' in row)) return <Line line={row} />
  return <p className="cap">输出太快，这里省略了 {count(row.missed)} 行</p>
})

function Line({ line }: { line: LogLine }) {
  return (
    <div className="log-line" data-stream={line.stream}>
      {line.text}
      {line.cut && <span className="cap"> …这一行过长，后面的内容没有保留</span>}
    </div>
  )
}
