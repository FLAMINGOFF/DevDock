import { useMutation } from '@tanstack/react-query'
import { useState } from 'react'
import { useNavigation } from '../../app/navigation'
import { useNotice } from '../../app/notice'
import { useSpace } from '../../bridge/space'
import type { ProjectCard, ProjectEdit } from '../../bridge/types'
import { Button } from '../../components/Button'
import { Dialog } from '../../components/Dialog'
import { Problem } from '../../components/Problem'
import { useGitAccess } from './GitAccess'

export function ProjectSettings(props: { project: ProjectCard; onClose: () => void }) {
  const { project, onClose } = props
  const { api } = useSpace()
  const { go } = useNavigation()
  const { say } = useNotice()
  const [opened] = useState(project)
  const [name, setName] = useState(opened.name)
  const [pinned, setPinned] = useState(opened.pinned)
  const access = useGitAccess(project.id)
  const edit = useMutation({
    mutationFn: (edit: ProjectEdit) => api.editProject(project.id, edit),
    onSuccess: (_, edit) => {
      if (edit.hidden) say(`已从列表移除 ${project.name}，可以在扫描结果中恢复`)
    },
  })
  const submit = (change: ProjectEdit) =>
    edit.mutate(change, {
      // 等待期间已经关掉对话框或去了别处时，留在那里。
      onSuccess: () => {
        if (change.hidden) go({ page: 'home' })
        onClose()
      },
    })
  // 只保存在这里改过的。没有动过的一项，可能是上一次保存完成之前的旧内容。
  const changed: ProjectEdit = {
    ...(name !== opened.name && { name }),
    ...(pinned !== opened.pinned && { pinned }),
  }
  const failure = edit.error ?? access.error
  return (
    <Dialog
      title="项目设置"
      action="保存"
      busy={edit.isPending}
      disabled={name.trim() === ''}
      onConfirm={() => submit(changed)}
      onClose={onClose}
    >
      <label className="field">
        显示名
        <input
          data-focus
          value={name}
          maxLength={80}
          onChange={event => setName(event.target.value)}
        />
      </label>
      <label className="check">
        <input
          type="checkbox"
          checked={pinned}
          onChange={event => setPinned(event.target.checked)}
        />
        固定在项目列表最前面
      </label>
      <div className="stack-tight">
        {project.gitAccess === 'allowed' && (
          <div className="line">
            <span className="cap">已允许用本机 Git 读取这个项目。</span>
            <Button busy={access.isPending} onClick={() => access.mutate(false)}>
              停止读取 Git
            </Button>
          </div>
        )}
        <div className="line">
          <span className="cap">移除后不再显示，磁盘上的文件、书签和资料关联都保留。</span>
          <Button busy={edit.isPending} onClick={() => submit({ hidden: true })}>
            从列表移除
          </Button>
        </div>
      </div>
      {failure && <Problem failure={failure} />}
    </Dialog>
  )
}
