import { useMutation, useQueryClient } from '@tanstack/react-query'
import { createContext, useContext, useMemo, useState } from 'react'
import { machine, type Space } from '../bridge/commands'
import type { Failure } from '../bridge/errors'
import { SpaceProvider } from '../bridge/space'
import { ExitDialog } from './ExitDialog'
import { Workspace } from './Workspace'

interface SampleValue {
  active: boolean
  busy: boolean
  failure: Failure | null
  open: () => void
  reset: () => void
  leave: () => void
}

const SampleContext = createContext<SampleValue | null>(null)

/** 样例模式的开关。 */
export function useSample(): SampleValue {
  const value = useContext(SampleContext)
  if (!value) throw new Error('缺少 App')
  return value
}

export function App() {
  const client = useQueryClient()
  const [space, setSpace] = useState<Space>('local')
  // 样例重新生成后，原来的订阅和查询结果全部作废，换一个新的界面实例。
  const [round, setRound] = useState(0)
  const {
    mutate: open,
    isPending: opening,
    error: openFailure,
    reset: forget,
  } = useMutation({ mutationFn: machine.openSample, onSuccess: () => setSpace('sample') })
  const {
    mutate: reset,
    isPending: resetting,
    error: resetFailure,
  } = useMutation({
    mutationFn: machine.resetSample,
    onSuccess: () => {
      client.removeQueries({ queryKey: ['sample'] })
      setRound(round => round + 1)
      setSpace('sample')
    },
  })

  const sample = useMemo(
    () => ({
      active: space === 'sample',
      busy: opening || resetting,
      failure: openFailure ?? resetFailure,
      open: () => open(),
      reset: () => reset(),
      leave: () => {
        forget()
        setSpace('local')
      },
    }),
    [space, opening, resetting, openFailure, resetFailure, open, reset, forget],
  )

  return (
    <SampleContext value={sample}>
      <SpaceProvider key={`${space}-${round}`} space={space}>
        <Workspace />
      </SpaceProvider>
      <ExitDialog />
    </SampleContext>
  )
}
