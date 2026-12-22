import { join } from 'node:path'
import { test } from 'node:test'
import { launch, selectedInExplorer, until, windows } from './app.mjs'
import { Workspace } from './workspace.mjs'

test('真实工作区：两个工作树、空仓库、磁盘变化、重启恢复和目录改名', async t => {
  const workspace = new Workspace()
  let app
  t.after(async () => {
    await app?.close()
    await workspace.remove()
  })
  workspace.init('Harbor')
  workspace.write('Harbor/src/app.txt', '一\n二\n')
  const first = workspace.commit('Harbor', '第一版')
  workspace.write('Harbor/src/app.txt', '一\n二，改过\n三\n')
  workspace.commit('Harbor', '修正第二行')
  workspace.git('Harbor', 'worktree', 'add', '-q', '--detach', join('..', 'Harbor-hotfix'))
  workspace.write('Harbor-hotfix/src/app.txt', '一\n二，改过\n三，还没提交\n')
  workspace.write(`Harbor-review-${first}/审查报告.md`, '# 审查\n')
  workspace.init('空仓库')
  workspace.write('空仓库/草稿.txt', '1\n')
  workspace.write('笔记/想法.md', '# 想法\n')
  // 别的系统上测试不能操作目录选择窗口，由示例程序代替用户的选择。
  if (!windows) workspace.register()

  app = await launch(workspace.data)
  if (windows) {
    await app.click('添加工作区')
    await app.chooseFolder('选择要管理的工作区', workspace.path)
  }
  await app.click('work')
  await app.click('允许读取 Harbor 的 Git 状态')
  await app.click('允许读取 空仓库 的 Git 状态')

  await app.click('Harbor')
  await app.see('审查报告')
  await app.see('未暂存 1')
  await app.click('版本对比')
  await app.see('1 个文件发生变化')
  await app.pick('基准', 'Harbor · main')
  await app.pick('目标', 'Harbor-hotfix · 分离 HEAD')
  await app.see('提交内容相同')
  await app.see('src/app.txt')

  // 没有任何操作，磁盘上的变化也会出现。
  workspace.write('Harbor/新文件.txt', '你好\n')
  await app.see('新文件.txt')

  await app.click('空仓库')
  await app.see('尚无提交')
  await app.click('本地改动')
  await app.see('草稿.txt')

  await app.click('work')
  await app.see('扫描结果')
  await app.click('把 笔记 登记为项目')
  await app.click('笔记')
  await app.click('想法.md')
  await app.see('# 想法')
  if (windows) {
    await app.click('在文件管理器中显示 想法.md')
    const file = join(workspace.path, '笔记', '想法.md')
    await until('资源管理器选中 想法.md', () => selectedInExplorer(file))
  }

  await app.click('Harbor')
  await app.click('保存位置')
  await app.fill('下一步', '接着改第三行')
  await app.click('保存')
  await app.see('已保存 · 接着改第三行')
  await app.close()

  workspace.commit('Harbor', '又一次提交')
  app = await launch(workspace.data)
  await app.click('继续')
  await app.see('版本已变')
  await app.see('比保存时多 1 个提交，1 个文件不同。')
  await app.click('看看变了什么')
  await app.see('新文件.txt')

  await workspace.rename('Harbor', 'Harbor2')
  await app.see('找不到这个项目的目录')
  if (windows) {
    await app.click('选择新位置…')
    await app.chooseFolder('选择 Harbor 现在的位置', join(workspace.path, 'Harbor2'))
    await app.see('目录名和原来不同')
    await app.click('改用新位置')
    await app.gone('找不到这个项目的目录')
    await app.see('新文件.txt')
  }
})
