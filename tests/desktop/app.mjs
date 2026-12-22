//! 通过系统的 WebDriver 驱动真实的桌面程序，不需要额外依赖。
//!
//! Linux 使用 WebKitGTK 自带的 WebKitWebDriver，Windows 使用与 WebView2 同版本的
//! msedgedriver。每次启动都使用独立的临时数据目录。

import { spawn, spawnSync } from 'node:child_process'
import { once } from 'node:events'
import { createServer } from 'node:net'
import { join } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'

const windows = process.platform === 'win32'
const ELEMENT = 'element-6066-11e4-a52e-4f735466cecf'
const PATIENCE = 20_000

const root = join(import.meta.dirname, '..', '..')
const program =
  process.env.DEVDOCK_PROGRAM ??
  join(root, 'src-tauri', 'target', 'debug', windows ? 'devdock.exe' : 'devdock')

/** 启动程序并等待界面出现。`data` 是数据目录，沿用同一个目录即可验证重启后的内容。 */
export async function launch(data) {
  const started = []
  const start = (command, args, env) => {
    const child = spawn(command, args, {
      env: { ...process.env, DEVDOCK_DATA_DIR: data, ...env },
      stdio: ['ignore', 'ignore', 'inherit'],
    })
    started.push(child)
    return child
  }
  try {
    const port = await freePort()
    const base = `http://127.0.0.1:${port}`
    let desktop = null
    let capabilities
    if (windows) {
      // 新版 WebView2 不再接受驱动转交的启动参数，所以先启动程序，再让驱动接到调试端口上。
      const debug = await freePort()
      desktop = start(program, [], { DEVDOCK_DEBUG_PORT: debug })
      await until('WebView2 的调试端口', async () => {
        if (desktop.exitCode !== null) throw new Error(`程序已退出，代码 ${desktop.exitCode}`)
        return (await fetch(`http://127.0.0.1:${debug}/json/version`)).ok
      })
      start(join(process.env.EDGEWEBDRIVER ?? '', 'msedgedriver.exe'), [`--port=${port}`])
      capabilities = {
        browserName: 'webview2',
        'ms:edgeOptions': { debuggerAddress: `127.0.0.1:${debug}` },
      }
    } else {
      start('WebKitWebDriver', [`--port=${port}`], { TAURI_WEBVIEW_AUTOMATION: 'true' })
      capabilities = { 'webkitgtk:browserOptions': { binary: program } }
    }
    await until('WebDriver 就绪', async () => (await request(base, 'GET', '/status')).ready)
    const { sessionId } = await request(base, 'POST', '/session', {
      capabilities: { alwaysMatch: capabilities },
    })
    const app = new App(`${base}/session/${sessionId}`, started.at(-1), desktop)
    await app.see('DevDock')
    return app
  } catch (error) {
    for (const child of started) child.kill()
    throw error
  }
}

class App {
  #session
  #driver
  #desktop
  #exited

  /** `desktop` 是由测试启动的程序。为空表示程序由驱动启动。 */
  constructor(session, driver, desktop) {
    this.#session = session
    this.#driver = driver
    this.#desktop = desktop
    this.#exited = Promise.all([driver, desktop].filter(Boolean).map(child => once(child, 'exit')))
  }

  #call(method, path, body) {
    return request(this.#session, method, path, body)
  }

  /** 等不到时附上页面当时的文字，便于从日志里判断停在了哪一步。 */
  async #until(description, attempt) {
    try {
      return await until(description, attempt)
    } catch (error) {
      const text = await this.text().catch(cause => `（读不到页面：${cause.message}）`)
      throw new Error(`${error.message}。页面上是：\n${text}`, { cause: error.cause })
    }
  }

  /** 依次尝试各个写法，返回第一个看得见的元素。 */
  #find(description, paths) {
    return this.#until(description, async () => {
      for (const value of paths) {
        for (const element of await this.#call('POST', '/elements', { using: 'xpath', value })) {
          const id = element[ELEMENT]
          if (await this.#call('GET', `/element/${id}/displayed`)) return id
        }
      }
    })
  }

  /** 点击名称符合的控件。没有完全相同的，就找以它开头的，例如后面带数量的标签。 */
  async click(name) {
    const text = literal(name)
    const controls =
      '//*[self::button or self::summary or self::label or @role="option"][not(@disabled)]'
    const id = await this.#find(`控件「${name}」`, [
      `${controls}[@aria-label=${text} or normalize-space()=${text} or .//b[normalize-space()=${text}]]`,
      `${controls}[starts-with(normalize-space(), ${text})]`,
    ])
    await this.#call('POST', `/element/${id}/click`, {})
  }

  /** 在标签符合的输入框里写入文字。 */
  async fill(label, value) {
    const id = await this.#field(label, 'self::input or self::textarea')
    await this.#call('POST', `/element/${id}/clear`, {})
    await this.#call('POST', `/element/${id}/value`, { text: value })
  }

  /** 在标签符合的下拉列表里选择以 `option` 开头的一项。 */
  async pick(label, option) {
    const id = await this.#field(label, 'self::select')
    const [choice] = await this.#call('POST', `/element/${id}/elements`, {
      using: 'xpath',
      value: `.//option[starts-with(normalize-space(), ${literal(option)})]`,
    })
    if (!choice) throw new Error(`「${label}」里没有「${option}」`)
    await this.#call('POST', `/element/${choice[ELEMENT]}/click`, {})
  }

  #field(label, kind) {
    const text = literal(label)
    return this.#find(`输入框「${label}」`, [
      `//*[${kind}][@aria-label=${text} or ancestor::label[starts-with(normalize-space(), ${text})]]`,
    ])
  }

  /** 等待文字出现在页面上。 */
  async see(text) {
    await this.#until(`文字「${text}」`, async () => (await this.text()).includes(text))
  }

  async gone(text) {
    await this.#until(`文字「${text}」消失`, async () => !(await this.text()).includes(text))
  }

  /** 页面上看得见的全部文字。 */
  text() {
    return this.run('return document.body.innerText')
  }

  run(script, ...args) {
    return this.#call('POST', '/execute/sync', { script, args })
  }

  async resize(width, height) {
    await this.#call('POST', '/window/rect', { width, height })
  }

  /** PNG 图像。 */
  async screenshot() {
    return Buffer.from(await this.#call('GET', '/screenshot'), 'base64')
  }

  /** 正常关闭窗口并等待程序退出。 */
  async close() {
    if (this.#desktop) {
      // 不带 /F 的 taskkill 只向窗口发送关闭请求，与点击关闭按钮相同。
      spawnSync('taskkill', ['/PID', `${this.#desktop.pid}`])
    } else {
      await this.#call('DELETE', '/window').catch(() => {})
    }
    await this.#call('DELETE', '').catch(() => {})
    this.#driver.kill()
    await this.#exited
  }
}

async function request(base, method, path, body) {
  const response = await fetch(base + path, {
    method,
    headers: { 'content-type': 'application/json' },
    body: body && JSON.stringify(body),
  })
  const { value } = await response.json()
  if (!response.ok) throw new Error(`${method} ${path}：${value.error} ${value.message}`)
  return value
}

/** 反复尝试，直到得到结果。页面更新期间元素可能失效，此时重新查找。 */
async function until(description, attempt) {
  const deadline = Date.now() + PATIENCE
  let last
  while (Date.now() < deadline) {
    try {
      const result = await attempt()
      if (result) return result
    } catch (error) {
      last = error
    }
    await sleep(100)
  }
  throw new Error(`等待${description}超时`, { cause: last })
}

/** XPath 没有转义写法，含双引号的文字改用单引号包起来。 */
function literal(text) {
  return text.includes('"') ? `'${text}'` : `"${text}"`
}

async function freePort() {
  const server = createServer().listen(0, '127.0.0.1')
  await once(server, 'listening')
  const { port } = server.address()
  server.close()
  return port
}
