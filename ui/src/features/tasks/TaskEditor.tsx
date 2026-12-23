import { useMutation } from '@tanstack/react-query'
import { type ChangeEvent, useState } from 'react'
import { useNavigation } from '../../app/navigation'
import { useNotice } from '../../app/notice'
import { useSpace } from '../../bridge/space'
import type { BrokenSpec, ProjectView, TaskDraft } from '../../bridge/types'
import { Dialog } from '../../components/Dialog'
import { Icon } from '../../components/Icon'
import { Problem } from '../../components/Problem'
import { type Form, toForm, toSpec } from './form'
import { KINDS } from './labels'

interface Props {
  view: ProjectView
  draft: TaskDraft
  /** 原来的内容不能识别，正在重新填写。 */
  broken: BrokenSpec | null
  onClose: () => void
}

/** 新建或修改任务。保存不会运行任何东西。 */
export function TaskEditor({ view, draft, broken, onClose }: Props) {
  const { api } = useSpace()
  const { choose } = useNavigation()
  const { say } = useNotice()
  const [form, setForm] = useState(() => toForm(draft))
  const save = useMutation({
    mutationFn: async () => {
      const { name, worktreeId } = form
      return api.saveTask({ ...draft, name, worktreeId, spec: toSpec(form) })
    },
    onSuccess: () => say(`已保存任务 ${form.name.trim()}`),
  })
  const submit = () =>
    save.mutate(undefined, {
      // 等待期间已经关掉对话框或去了别处时，不再改变那里的选择。
      onSuccess: taskId => {
        choose({ taskId, worktreeId: form.worktreeId })
        onClose()
      },
    })
  const text = (field: keyof Form) => ({
    value: String(form[field] ?? ''),
    onChange: (event: ChangeEvent<HTMLInputElement | HTMLTextAreaElement | HTMLSelectElement>) =>
      setForm({ ...form, [field]: event.target.value }),
  })
  const service = form.kind === 'service'
  const tool = form.origin === 'tool'
  // 工作区之外的目录不能新选。任务已经绑定在那里时仍然列出，用户才看得出现在绑定的是哪里。
  const away = view.retained.find(tree => tree.id === draft.worktreeId)
  return (
    <Dialog
      title={draft.seen ? '编辑任务' : '新建任务'}
      action="保存"
      busy={save.isPending}
      disabled={form.name.trim() === '' || form.program.trim() === ''}
      onConfirm={submit}
      onClose={onClose}
    >
      {broken && <Stored broken={broken} open />}
      <label className="field">
        名称
        <input data-focus maxLength={80} placeholder="例如：运行测试" {...text('name')} />
      </label>
      <fieldset className="bar">
        <legend className="hidden">类型</legend>
        {(['once', 'service'] as const).map(kind => (
          <label key={kind} className="check">
            <input
              type="radio"
              name="kind"
              checked={form.kind === kind}
              onChange={() => setForm({ ...form, kind })}
            />
            {KINDS[kind]}
          </label>
        ))}
      </fieldset>
      <p className="cap">
        {service
          ? '一直运行，直到你停止它。自己退出会显示为意外退出。'
          : '运行到结束，按退出码判断成功或失败。'}
      </p>
      {(view.worktrees.length > 1 || away) && (
        <label className="field">
          在哪个工作树运行
          <select
            value={form.worktreeId ?? ''}
            onChange={event => setForm({ ...form, worktreeId: event.target.value || null })}
          >
            {form.worktreeId === null && <option value="">{view.project.path}</option>}
            {away && <option value={away.id}>{away.path}（在工作区之外）</option>}
            {view.worktrees.map(tree => (
              <option key={tree.id} value={tree.id}>
                {tree.path}
              </option>
            ))}
          </select>
          {away && form.worktreeId === away.id && (
            <span className="cap">
              要保存和运行，请先把这个目录添加为工作区，或者改选另一个工作树。
            </span>
          )}
        </label>
      )}
      <fieldset className="stack-tight">
        <legend className="hidden">程序</legend>
        <div className="bar">
          <label className="check">
            <input
              type="radio"
              name="origin"
              checked={!tool}
              onChange={() => setForm({ ...form, origin: 'worktree' })}
            />
            项目里的程序
          </label>
          <label className="check">
            <input
              type="radio"
              name="origin"
              checked={tool}
              onChange={() => setForm({ ...form, origin: 'tool' })}
            />
            本机安装的工具
          </label>
        </div>
        <label className="field">
          {tool ? '工具名称' : '程序位置'}
          <input placeholder={tool ? '例如：go' : '例如：bin/harbor.exe'} {...text('program')} />
        </label>
      </fieldset>
      <label className="field">
        参数
        <textarea rows={4} spellCheck={false} className="mono" {...text('args')} />
        <span className="cap">
          每行一个，按原样传给程序。不经过命令行，所以没有管道、重定向和变量。参数会原样保存和显示，不要写密码或令牌。
        </span>
      </label>
      {service && (
        <>
          <label className="field">
            端口
            <input inputMode="numeric" placeholder="不使用端口时留空" {...text('port')} />
            <span className="cap">
              参数里写 <code>{'{port}'}</code> 的地方会换成它，启动时可以临时改用别的端口。
            </span>
          </label>
          {form.port.trim() !== '' && (
            <label className="check">
              <input
                type="checkbox"
                checked={form.checks}
                onChange={event => setForm({ ...form, checks: event.target.checked })}
              />
              用 HTTP 检查服务是否就绪
            </label>
          )}
          {form.port.trim() !== '' && form.checks && (
            <div className="stack-tight inset">
              <div className="columns">
                <label className="field">
                  路径
                  <input {...text('path')} />
                </label>
                <label className="field">
                  状态码
                  <input inputMode="numeric" {...text('status')} />
                </label>
              </div>
              <label className="field">
                核对 JSON 字段
                <textarea
                  rows={2}
                  spellCheck={false}
                  className="mono"
                  placeholder={'service=HarborAPI\nstatus=ok'}
                  {...text('fields')}
                />
                <span className="cap">
                  每行一个「字段=值」，可以留空。填上服务名，就不会把别的程序当成它。
                </span>
              </label>
              <label className="field">
                多少秒之后仍不符合，就标为未就绪
                <input inputMode="numeric" {...text('seconds')} />
              </label>
            </div>
          )}
        </>
      )}
      <details>
        <summary className="cap">
          <Icon name="arrow" />
          启动时所在的目录
        </summary>
        <label className="field inset">
          <span className="hidden">启动时所在的目录</span>
          <input {...text('cwd')} />
          <span className="cap">
            相对任务目录，<code>.</code> 就是任务目录。一个仓库里有多个包时用来区分。
          </span>
        </label>
      </details>
      {save.error && <Problem failure={save.error} />}
    </Dialog>
  )
}

/** 不能识别的原文，供用户照着重新填写。 */
export function Stored({ broken, open }: { broken: BrokenSpec; open?: boolean }) {
  return (
    <details open={open}>
      <summary>
        <Icon name="arrow" />
        原来保存的内容
      </summary>
      <pre className="command">{broken.stored}</pre>
    </details>
  )
}
