import { memo, useLayoutEffect, useRef, useState } from 'react'
import type { LogLine } from '../../bridge/types'
import { Button } from '../../components/Button'
import { count } from '../../components/format'
import { Problem } from '../../components/Problem'
import type { Output, Row } from './follow'

/** 离底部这么近就算在看最新的内容。 */
const NEAR = 24

/** 近期输出，按纯文本显示。停在底部时跟随最新内容，向上翻看时不再滚动。 */
export function RunLog({ output }: { output: Output }) {
  const { rows, open, dropped, failure } = output
  const box = useRef<HTMLDivElement>(null)
  const position = useRef(0)
  const [reading, setReading] = useState(false)
  // 每来一批新内容都要滚动一次。
  useLayoutEffect(() => {
    if (!reading && box.current) box.current.scrollTop = box.current.scrollHeight
  }, [output, reading])

  const onScroll = () => {
    if (!box.current) return
    const { scrollTop, scrollHeight, clientHeight } = box.current
    const near = scrollHeight - scrollTop - clientHeight <= NEAR
    // 内容变多也会离开底部，只有向上移动才是用户在翻看。
    if (near) setReading(false)
    else if (scrollTop < position.current) setReading(true)
    position.current = scrollTop
  }
  const empty = rows.length === 0 && open.length === 0
  return (
    <div className="log">
      {/* biome-ignore lint/a11y/noNoninteractiveTabindex: 内容会滚动，需要能用键盘到达 */}
      <div ref={box} role="log" aria-label="输出" aria-live="off" tabIndex={0} onScroll={onScroll}>
        {dropped > 0 && <p className="cap">开头的 {count(dropped)} 行已不再保留</p>}
        {rows.map(row => (
          <LogRow key={`${row.seq}${'missed' in row ? '-gap' : ''}`} row={row} />
        ))}
        {open.map(line => (
          <Line key={line.stream} line={line} />
        ))}
        {empty && <p className="cap">还没有输出</p>}
      </div>
      {reading && (
        <Button icon="arrow" onClick={() => setReading(false)}>
          回到最新
        </Button>
      )}
      {failure && <Problem failure={failure} />}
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
