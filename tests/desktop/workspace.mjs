//! 在临时目录里搭出真实的工作区。仓库都由本机 Git 现场生成，提交编号每次不同。

import { execFileSync, spawn } from 'node:child_process'
import { once } from 'node:events'
import {
  copyFileSync,
  mkdirSync,
  mkdtempSync,
  realpathSync,
  renameSync,
  rmSync,
  writeFileSync,
} from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'

const AUTHOR = {
  GIT_AUTHOR_NAME: 'Demo',
  GIT_AUTHOR_EMAIL: 'demo@example.invalid',
  GIT_COMMITTER_NAME: 'Demo',
  GIT_COMMITTER_EMAIL: 'demo@example.invalid',
}

const built = join(import.meta.dirname, '..', '..', 'src-tauri', 'target', 'debug')
const suffix = process.platform === 'win32' ? '.exe' : ''
const scanner = join(built, 'examples', `scan${suffix}`)
/** 虚构的 HarborAPI 服务。 */
const demo = join(built, `harbor-demo${suffix}`)

/** 不由 DevDock 启动的服务，占住一个端口并返回同样的健康响应。 */
export async function outsider(port) {
  const child = spawn(demo, ['demo', '-fast', '-listen', `127.0.0.1:${port}`])
  await once(child.stdout, 'data')
  return child
}

/** Windows 不允许改动别的程序正在使用的文件。和在资源管理器里操作一样，稍后再试。 */
async function patiently(action) {
  for (let left = 50; ; left -= 1) {
    try {
      return action()
    } catch (error) {
      const busy = ['EBUSY', 'EPERM', 'EACCES', 'ENOTEMPTY'].includes(error.code)
      if (left === 0 || !busy) throw error
    }
    await sleep(200)
  }
}

export class Workspace {
  #base = realpathSync.native(mkdtempSync(join(tmpdir(), 'devdock-')))
  /** 程序的数据目录。 */
  data = join(this.#base, 'data')
  /** 作为工作区添加的目录。 */
  path = join(this.#base, 'work')

  constructor() {
    mkdirSync(this.path)
  }

  /** 写入一个文件，路径相对工作区。 */
  write(path, text) {
    const file = join(this.path, path)
    mkdirSync(dirname(file), { recursive: true })
    writeFileSync(file, text)
  }

  /** 把演示服务放到项目里，当作构建结果。 */
  install(path) {
    const file = join(this.path, path)
    mkdirSync(dirname(file), { recursive: true })
    copyFileSync(demo, file)
  }

  /** 给目录改名。恰好有一次 Git 查询在里面运行时要等它结束。 */
  async rename(from, to) {
    await patiently(() => renameSync(join(this.path, from), join(this.path, to)))
  }

  git(folder, ...args) {
    const options = { cwd: join(this.path, folder), env: { ...process.env, ...AUTHOR } }
    // Git for Windows 默认会转换换行，并逐个文件提醒一遍。
    return execFileSync('git', ['-c', 'core.autocrlf=false', ...args], options)
      .toString()
      .trim()
  }

  init(folder) {
    mkdirSync(join(this.path, folder), { recursive: true })
    this.git(folder, 'init', '-q', '-b', 'main')
  }

  /** 提交全部改动，返回短号。 */
  commit(folder, message) {
    this.git(folder, 'add', '-A')
    this.git(folder, 'commit', '-q', '-m', message)
    return this.git(folder, 'rev-parse', '--short=7', 'HEAD')
  }

  /**
   * 把工作区登记到数据目录，并允许读取其中几个项目的 Git。
   *
   * 系统的目录选择窗口不能由 WebDriver 操作，所以由示例程序代替用户的选择。
   */
  register(...allowed) {
    const access = allowed.flatMap(name => ['--allow', name])
    execFileSync(scanner, ['--data', this.data, this.path, ...access])
  }

  /**
   * 删除整个临时目录。
   *
   * 程序退出之后，WebView2 的进程还会写完几个文件才结束。删到一半的目录里可能又多出内容，所以
   * 每次都从头删一遍。
   */
  async remove() {
    await patiently(() => rmSync(this.#base, { recursive: true, force: true }))
  }
}
