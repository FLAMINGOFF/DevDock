import { ok } from 'node:assert/strict'
import { test } from 'node:test'
import { freePort, launch } from './app.mjs'
import { Workspace } from './workspace.mjs'

test('从样例开始：确认、忽略、保存位置、运行任务，重启后接着做，最后重新生成', async t => {
  const workspace = new Workspace()
  let app
  // 先关闭程序。Windows 不允许删除正在使用的文件。
  t.after(async () => {
    await app?.close()
    await workspace.remove()
  })
  app = await launch(workspace.data)

  await app.see('从上次停下的地方继续')
  await app.click('设置')
  await app.see('打开数据目录')
  ok(await app.run('return document.body.scrollHeight <= innerHeight'), '顶栏和底栏会被滚走')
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

  // 运行中的任务占用着样例里的程序，先停止才能重新生成。
  await app.click('任务与服务')
  await app.click('演示服务')
  await app.click('启动…')
  await app.fill('端口', String(await freePort()))
  await app.click('启动')
  await app.see('已就绪')
  await app.click('设置')
  await app.click('重新生成样例')
  await app.see('样例里还有任务在运行，请先停止。')
  await app.click('HarborAPI')
  await app.click('停止')
  await app.see('已停止')
  await app.click('设置')
  await app.click('重新生成样例')
  // 生成好之后回到首页，之前的处理都不在了。
  await app.gone('重新生成样例')
  await app.click('HarborAPI')
  await app.see('已忽略 0')
  await app.click('任务与服务')
  await app.see('还没有运行过')
})
