import { useMutation, useQueryClient } from '@tanstack/react-query'
import { type ReactNode, useState } from 'react'
import { useSample } from '../../app/App'
import { useNavigation } from '../../app/navigation'
import { useNotice } from '../../app/notice'
import { machine } from '../../bridge/commands'
import { useTools } from '../../bridge/space'
import type { Overview, RootView, Tools } from '../../bridge/types'
import { Button } from '../../components/Button'
import { Loading, Tag, Time } from '../../components/bits'
import { Problem } from '../../components/Problem'
import { RemoveRoot } from '../projects/RemoveRoot'
import { useAddRoot } from '../projects/scans'

export function SettingsPage({ overview }: { overview: Overview }) {
  const tools = useTools()
  return (
    <>
      <h1>设置</h1>
      <Roots roots={overview.roots} />
      {tools.isPending && <Loading />}
      {tools.error && <Problem failure={tools.error} retry={() => void tools.refetch()} />}
      {tools.data && (
        <>
          <Git tools={tools.data} />
          <Editor tools={tools.data} />
        </>
      )}
      <Sample />
      <Data />
    </>
  )
}

function Panel({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="sheet">
      <h2>{title}</h2>
      {children}
    </section>
  )
}

function Roots({ roots }: { roots: RootView[] }) {
  const { go } = useNavigation()
  const add = useAddRoot()
  const [removing, setRemoving] = useState<RootView | null>(null)
  return (
    <Panel title="工作区">
      <p className="cap">DevDock 只读取这些目录里的内容，不跟随通往别处的链接。</p>
      <div className="rows">
        {roots.map(root => (
          <div key={root.id} className="row wrap">
            <div className="grow">
              <code>{root.path}</code>
              <div className="cap">
                {root.scannedMs === null ? (
                  '还没有完整扫描过'
                ) : (
                  <>
                    上次完整扫描：
                    <Time ms={root.scannedMs} />
                  </>
                )}
              </div>
            </div>
            <Button onClick={() => go({ page: 'scan', rootId: root.id })}>扫描结果</Button>
            <Button aria-label={`移除 ${root.path}`} onClick={() => setRemoving(root)}>
              移除…
            </Button>
          </div>
        ))}
      </div>
      <div className="bar">
        <Button icon="plus" busy={add.isPending} onClick={() => add.mutate()}>
          添加工作区
        </Button>
      </div>
      {add.error && <Problem failure={add.error} />}
      {removing && <RemoveRoot root={removing} onClose={() => setRemoving(null)} />}
    </Panel>
  )
}

/** 修改工具设置的命令都返回最新的完整设置。 */
function useToolChange<T = void>(change: (value: T) => Promise<Tools>) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: change,
    onSuccess: tools => client.setQueryData(['tools'], tools),
  })
}

function Git({ tools: { git } }: { tools: Tools }) {
  const pick = useToolChange(machine.pickGit)
  const reset = useToolChange(machine.resetGit)
  const failure = pick.error ?? reset.error
  return (
    <Panel title="Git">
      <div className="facts">
        {git.program && <code>{git.program}</code>}
        {git.version && <Tag tone="yes">Git {git.version}</Tag>}
        {git.program && <span className="cap">{git.custom ? '由你指定' : '自动找到'}</span>}
      </div>
      {git.issue && <p className="note warn">{git.issue.message}</p>}
      <div className="bar">
        <Button busy={pick.isPending} onClick={() => pick.mutate()}>
          指定其他 Git…
        </Button>
        {git.custom && (
          <Button busy={reset.isPending} onClick={() => reset.mutate()}>
            恢复自动查找
          </Button>
        )}
      </div>
      {failure && <Problem failure={failure} />}
    </Panel>
  )
}

function Editor({ tools: { editor, editors } }: { tools: Tools }) {
  const use = useToolChange(machine.useEditor)
  const pick = useToolChange(machine.pickEditor)
  const failure = use.error ?? pick.error
  const known = editor === null || editors.includes(editor) ? editors : [editor, ...editors]
  return (
    <Panel title="编辑器">
      <p className="cap">「用编辑器打开」会启动这个程序，并把目录或文件交给它。</p>
      <label className="field">
        使用
        <select
          value={editor ?? ''}
          disabled={use.isPending}
          onChange={event => use.mutate(event.target.value || null)}
        >
          <option value="">还没有选择</option>
          {known.map(program => (
            <option key={program} value={program}>
              {program}
            </option>
          ))}
        </select>
      </label>
      <div className="bar">
        <Button busy={pick.isPending} onClick={() => pick.mutate()}>
          指定其他编辑器…
        </Button>
      </div>
      {failure && <Problem failure={failure} />}
    </Panel>
  )
}

function Sample() {
  const sample = useSample()
  return (
    <Panel title="样例">
      <p className="cap">虚构的项目和报告，写在 DevDock 自己的数据目录里，与你的工作区互不影响。</p>
      <div className="bar">
        {!sample.active && (
          <Button icon="stack" busy={sample.busy} onClick={sample.open}>
            打开样例
          </Button>
        )}
        <Button busy={sample.busy} onClick={sample.reset}>
          重新生成样例
        </Button>
      </div>
      {sample.failure && <Problem failure={sample.failure} />}
    </Panel>
  )
}

function Data() {
  const { warn } = useNotice()
  return (
    <Panel title="数据">
      <p className="cap">
        保存在本机的内容：工作区和项目的位置、你确认或忽略过的资料、任务及其参数、每次运行的结果、书签与备注。不保存源码、报告正文和程序输出，也不会上传。
      </p>
      <div className="bar">
        <Button icon="folder" onClick={() => void machine.openDataFolder().catch(warn)}>
          打开数据目录
        </Button>
      </div>
    </Panel>
  )
}
