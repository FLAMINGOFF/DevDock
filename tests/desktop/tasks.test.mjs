import { equal, ok } from 'node:assert/strict'
import { connect } from 'node:net'
import { test } from 'node:test'
import { freePort, launch, launchAgain, until, windows } from './app.mjs'
import { outsider, Workspace } from './workspace.mjs'

test('任务：端口被占用时换一个，停止后没有残留，退出前先停止', async t => {
  const workspace = new Workspace()
  let app
  let other
  t.after(async () => {
    other?.kill()
    await app?.close()
    await workspace.remove()
  })
  workspace.write('Harbor/go.mod', 'module harbor\n')
  workspace.install('Harbor/bin/harbor.exe')
  workspace.register()
  const port = await freePort()
  other = await outsider(port)

  app = await launch(workspace.data)
  await app.click('Harbor')
  await app.click('任务与服务')
  await app.see('还没有任务')
  await add('演示服务', 'demo\n-fast\n-child\n-listen\n127.0.0.1:{port}', async () => {
    await app.click('常驻服务')
    await app.fill('端口', String(port))
    await app.click('用 HTTP 检查服务是否就绪')
    await app.fill('路径', '/health')
    await app.fill('核对 JSON 字段', 'service=HarborAPI\nstatus=ok')
  })

  await app.click('启动…')
  await app.see('DevDock 不会结束它')
  await app.click('改用')
  await app.see('在这里换端口只对这一次有效')
  await app.click('启动')
  await app.see('已就绪')
  await app.see('由这次运行监听')
  const [, child] = await app.shows(/子进程正在监听 127\.0\.0\.1:(\d+)/)
  ok(await listening(child))
  await app.click('停止')
  await app.see('已停止')
  equal(await listening(child), false, '子进程没有一并结束')
  ok(await listening(port), '外部程序应继续运行')

  await add('运行测试', 'test')
  await app.click('运行…')
  await app.click('运行')
  await app.see('全部通过')
  await app.see('成功')

  await app.click('演示服务')
  other.kill()
  await until('端口空出来', async () => !(await listening(port)))
  await app.click('启动…')
  await app.click('启动')
  await app.see('已就绪')
  if (windows) {
    await leaveRunning()
  } else {
    // Linux 的驱动会直接结束程序，所以先等停止完成。
    await app.click('停止')
    await app.see('已停止')
  }
  equal(await listening(port), false, '退出后服务还在运行')
  await app.close()

  app = await launch(workspace.data)
  await app.click('Harbor')
  await app.click('任务与服务')
  await app.click('最近 2 次运行')
  await app.see('已停止')

  async function add(name, args, more = () => {}) {
    await app.click('新建任务')
    await app.fill('名称', name)
    await app.fill('程序位置', 'bin/harbor.exe')
    await app.fill('参数', args)
    await more()
    await app.click('保存')
    await app.see(`已保存任务 ${name}`)
  }

  /** 关闭窗口：取消、收进托盘、再次启动唤醒，最后停止并退出。 */
  async function leaveRunning() {
    // 接连要求两次也只问一遍。
    app.requestCloseTwice()
    await app.see('还有任务在运行')
    await app.click('取消')
    await app.gone('还有任务在运行')
    equal(app.systemDialogs(), 0, '又弹出了一个系统对话框')

    app.requestClose()
    await app.click('留在后台运行')
    await until('窗口收起', () => !app.visible())
    ok(await listening(port))
    await launchAgain(workspace.data)
    await until('窗口重新出现', () => app.visible())

    app.requestClose()
    await app.click('停止并退出')
    await app.exited()
  }
})

function listening(port) {
  return new Promise(resolve => {
    const socket = connect({ host: '127.0.0.1', port: Number(port) })
    socket.on('connect', () => resolve(true) || socket.destroy())
    socket.on('error', () => resolve(false))
  })
}
