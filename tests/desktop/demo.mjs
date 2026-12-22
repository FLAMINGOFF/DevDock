//! 按设计稿里的顺序演示一遍样例，逐步截图，再合成动画。
//!
//! 用法：node tests/desktop/demo.mjs [动画文件]，需要 ffmpeg。样例里的服务使用 8080 端口。

import { execFileSync } from 'node:child_process'
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'
import { launch } from './app.mjs'
import { Workspace } from './workspace.mjs'

const target = resolve(process.argv[2] ?? join(import.meta.dirname, '../../docs/images/demo.webp'))
/** 在将要点击的控件外面画一圈。 */
const RING = `arguments[0].style.cssText = arguments[1] ? 'outline: 3px solid #f08c00; outline-offset: 2px' : ''`

const folder = mkdtempSync(join(tmpdir(), 'devdock-demo-'))
const workspace = new Workspace()
const script = []
let app
try {
  await record()
  await app.close()
  compose()
} finally {
  await app?.close()
  await workspace.remove()
  rmSync(folder, { recursive: true, force: true })
}

async function record() {
  app = await launch(workspace.data)
  await app.resize(1180, 780)
  await app.see('从上次停下的地方继续')
  await hold(1)
  await press('打开样例')
  await app.see('HarborAPI')
  await hold(1)

  // 同一个提交关联着两份不同的报告。
  const head = workspace.git('../data/sample/workspace/HarborAPI', 'rev-parse', '--short=7', 'HEAD')
  await app.fill('搜索', head)
  await app.see(`HarborAPI-review-${head}`)
  await hold(2)
  await press(`HarborAPI-review6-${head}`)
  await app.click('第六轮验收报告.md')
  await app.see('# 第六轮验收报告')
  await hold(2)
  await press('第五轮验收报告')
  await app.click('第五轮验收报告.md')
  await app.see('# 第五轮验收报告')
  await hold(2)

  await press('第四轮验收报告')
  await press('与当前版本比较')
  await app.see('个文件发生变化')
  await hold(2)

  await press('任务与服务')
  await press('启动…')
  await app.see('只运行你信任的代码')
  await hold(1)
  await press('启动')
  await app.see('已就绪')
  await hold(2)
  await press('演示服务（启动较慢）')
  await press('启动…')
  await app.see('改用')
  await hold(2)
  await press('改用')
  await press('启动')
  await app.shows(/端口 8081\s+由这次运行监听\s+GET \/health\s+符合/)
  await hold(2)

  await press('保存位置')
  await app.fill('下一步', '核对重启后的健康检查结果')
  await hold(1)
  await press('保存')
  await app.see('已保存 · 核对重启后的健康检查结果')
  await hold(1)

  await app.click('停止')
  await app.see('已停止')
  await app.click('演示服务')
  await app.click('停止')
  await app.gone('运行中')
}

/** 标出控件，停一下，再点击。 */
async function press(name) {
  await app.click(name, async control => {
    await app.run(RING, control, true)
    await hold(0.6)
    await app.run(RING, control, false)
  })
}

/** 当前画面停留 `seconds` 秒。 */
async function hold(seconds) {
  // 等过渡效果结束。
  await sleep(300)
  const name = `${script.length}.png`
  writeFileSync(join(folder, name), await app.screenshot())
  script.push(`file '${name}'\nduration ${seconds}`)
}

function compose() {
  const list = join(folder, 'frames.txt')
  // 最后一帧要再写一次，否则它的时长不起作用。
  writeFileSync(list, [...script, script.at(-1).split('\n')[0]].join('\n'))
  execFileSync(
    'ffmpeg',
    [
      ...['-hide_banner', '-loglevel', 'error', '-y', '-f', 'concat', '-i', list],
      ...['-fps_mode', 'vfr', '-loop', '0', '-c:v', 'libwebp_anim', '-lossless', '1'],
      target,
    ],
    { stdio: 'inherit' },
  )
}
