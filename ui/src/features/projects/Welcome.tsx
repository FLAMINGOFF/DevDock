import { useSample } from '../../app/App'
import { Button } from '../../components/Button'
import { Problem } from '../../components/Problem'
import { useAddRoot } from './scans'

export function Welcome() {
  const add = useAddRoot()
  const sample = useSample()
  const failure = add.error ?? sample.failure
  return (
    <section className="welcome">
      <h1>从上次停下的地方继续</h1>
      <p>
        选一个存放项目的目录。DevDock
        会列出其中的项目、普通目录和被跳过的内容，扫描时只看目录和文件名。读取某个项目的 Git
        状态之前，会先征求你的同意。
      </p>
      <div className="bar">
        <Button kind="primary" icon="plus" busy={add.isPending} onClick={() => add.mutate()}>
          添加工作区
        </Button>
        <Button icon="stack" busy={sample.busy} onClick={sample.open}>
          {sample.busy ? '正在准备样例…' : '打开样例'}
        </Button>
      </div>
      <p className="cap">样例项目全部虚构，写在 DevDock 自己的数据目录里，与你的项目互不影响。</p>
      {failure && <Problem failure={failure} />}
    </section>
  )
}
