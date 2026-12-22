import { useNavigation } from '../../app/navigation'
import type { ProjectView } from '../../bridge/types'
import { Files } from '../materials/Files'

/** 普通目录的第一层内容。没有 Git 信息，因此不显示分支、提交或改动。 */
export function FolderContents({ view, file }: { view: ProjectView; file: string | null }) {
  const { choose } = useNavigation()
  if (view.presence !== 'present') return null
  return (
    <section className="sheet">
      <h2>项目文件</h2>
      <Files
        entries={view.entries}
        truncated={view.entriesTruncated}
        target={file => ({ kind: 'project', projectId: view.project.id, file })}
        file={file}
        onFile={file => choose({ file })}
      />
    </section>
  )
}
