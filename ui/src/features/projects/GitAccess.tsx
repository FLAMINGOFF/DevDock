import { useMutation } from '@tanstack/react-query'
import { useNavigation } from '../../app/navigation'
import { useSpace } from '../../bridge/space'
import type { ProjectCard, ProjectId } from '../../bridge/types'
import { Button } from '../../components/Button'
import { Problem } from '../../components/Problem'

export function useGitAccess(projectId: ProjectId) {
  const { api } = useSpace()
  const { follow } = useNavigation()
  return useMutation({
    mutationFn: (allowed: boolean) => api.setGitAccess(projectId, allowed),
    onSuccess: outcome => follow(projectId, outcome.projectId),
  })
}

/** 逐个项目征求许可。得到许可之前不会在这个目录运行任何 Git 命令。 */
export function GitAccess({ project }: { project: ProjectCard }) {
  const access = useGitAccess(project.id)
  return (
    <section className="sheet">
      <h2>{project.gitAccess === 'denied' ? '已停止读取 Git 状态' : '允许读取 Git 状态？'}</h2>
      <p>
        允许后，DevDock 会用本机的 Git
        查看分支、提交、工作树和未提交的改动，并把旁边目录名里的提交编号对应到版本。
      </p>
      <p className="cap">
        只运行只读查询，不执行仓库里的脚本，不联网，也不修改仓库。之后可以在项目设置里收回。
      </p>
      <div className="bar">
        <Button kind="primary" busy={access.isPending} onClick={() => access.mutate(true)}>
          允许读取 Git
        </Button>
      </div>
      {access.error && <Problem failure={access.error} />}
    </section>
  )
}
