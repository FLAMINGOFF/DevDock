//! 静默安装刚构建的安装包，启动、关闭、覆盖安装，再卸载。只能在 Windows 上运行。
//!
//! 用法：node tests/desktop/installer.mjs
//!
//! 它会安装到当前用户的默认位置，所以已经装有 DevDock 的电脑会直接退出，不做任何改动。

import { equal, ok } from 'node:assert/strict'
import { spawn, spawnSync } from 'node:child_process'
import { once } from 'node:events'
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { control, readWindow, SLOW_START, until } from './app.mjs'

const bundle = join(import.meta.dirname, '../../src-tauri/target/release/bundle/nsis')
const installed = join(process.env.LOCALAPPDATA, 'DevDock')
const program = join(installed, 'devdock.exe')
const shortcut = join(process.env.APPDATA, 'Microsoft/Windows/Start Menu/Programs/DevDock.lnk')

ok(!existsSync(installed), `${installed} 已经存在，没有运行测试`)
const [installer, ...others] = readdirSync(bundle).filter(name => name.endsWith('-setup.exe'))
ok(installer && others.length === 0, `${bundle} 里应当只有一个安装包`)

console.log(`安装 ${installer}`)
silently(join(bundle, installer))
for (const path of [program, join(installed, 'harbor-demo.exe'), shortcut]) {
  ok(existsSync(path), `没有安装 ${path}`)
}
// 运行库已经链接进程序，不要求用户另外安装。
for (const name of ['devdock.exe', 'harbor-demo.exe']) {
  const content = readFileSync(join(installed, name), 'latin1')
  ok(!/vcruntime\d+\.dll/i.test(content), `${name} 依赖 Visual C++ 运行库`)
}

const data = mkdtempSync(join(tmpdir(), 'devdock-'))
try {
  console.log('启动并关闭')
  const child = spawn(program, [], {
    env: { ...process.env, DEVDOCK_DATA_DIR: data },
    stdio: 'ignore',
  })
  const exited = once(child, 'exit')
  await until('窗口', () => control(child.pid, 'visible') === 'True')
  let text = ''
  const home = () => {
    text = readWindow(child.pid)
    return text.includes('打开样例')
  }
  const seen = await until('首页', home, SLOW_START).catch(error => error)
  console.log(`界面上有首页：${seen}\n${text}`)
  ok(existsSync(join(data, 'devdock.sqlite3')), '没有建立数据文件')
  equal(child.exitCode, null, '程序自己退出了')
  control(child.pid, 'close')
  const [code] = await exited
  equal(code, 0, '没有正常退出')

  console.log('覆盖安装')
  silently(join(bundle, installer))
  ok(existsSync(program), '覆盖安装后程序不见了')

  console.log('卸载')
  silently(join(installed, 'uninstall.exe'))
  // 卸载程序先把自己复制到临时目录再继续，所以要等它做完。
  await until('程序目录删除', () => !existsSync(installed))
  await until('快捷方式删除', () => !existsSync(shortcut))
  ok(existsSync(join(data, 'devdock.sqlite3')), '数据文件应当保留')
} finally {
  rmSync(data, { recursive: true, force: true, maxRetries: 20, retryDelay: 100 })
}
console.log('安装、启动、关闭、覆盖安装和卸载都正常')

function silently(file) {
  const { status, error } = spawnSync(file, ['/S'], { stdio: 'inherit' })
  equal(status, 0, `${file} 没有成功：${error ?? `退出码 ${status}`}`)
}
