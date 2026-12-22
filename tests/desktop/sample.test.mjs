import { ok } from 'node:assert/strict'
import { test } from 'node:test'
import { launch } from './app.mjs'
import { Workspace } from './workspace.mjs'

test('从样例开始：确认、忽略、保存位置、运行任务，重启后接着做', async t => {
  const workspace = new Workspace()
  let app
  // 先关闭程序。Windows 不允许删除正在使用的文件。
  t.after(async () => {
    await app?.close()
    workspace.remove()
  })
  app = await launch(workspace.data)

  await app.see('从上次停下的地方继续')
  await app.click('打开样例')
  await app.click('HarborAPI')
  await app.see('在本地只对应这一个提交')
  await app.click('第六轮验收报告.md')
  await app.see('虚构样例')
  await app.click('确认关联')
  await app.see('撤销确认')
  await app.click('第五轮验收报告')
  await app.see('第五轮验收报告.md')
  await app.click('忽略建议')
  await app.see('已忽略 1')

  await app.click('第六轮验收报告')
  await app.click('第六轮验收报告.md')
  await app.click('保存位置')
  await app.fill('下一步', '核对重启后的健康检查结果')
  await app.click('保存')
  await app.see('已保存 · 核对重启后的健康检查结果')

  await app.click('版本对比')
  await app.see('个文件发生变化')

  await app.click('任务与服务')
  await app.click('运行测试')
  await app.click('运行…')
  await app.click('运行')
  await app.see('全部通过（虚构结果）')
  await app.see('成功')
  await app.close()

  app = await launch(workspace.data)
  // 样例和真实工作区分开，重新启动后仍然从真实工作区开始。
  await app.see('从上次停下的地方继续')
  ok(!(await app.text()).includes('HarborAPI'))
  await app.click('打开样例')
  await app.see('继续上次的工作')
  await app.click('继续')
  await app.see('没有变化')
  await app.click('回到这个位置')
  await app.see('撤销确认')
  await app.see('虚构样例')
  await app.see('已忽略 1')
})
