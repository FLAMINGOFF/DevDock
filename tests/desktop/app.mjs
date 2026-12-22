//! 通过系统的 WebDriver 驱动真实的桌面程序，不需要额外依赖。
//!
//! Linux 使用 WebKitGTK 自带的 WebKitWebDriver，Windows 使用与 WebView2 同版本的
//! msedgedriver。每次启动都使用独立的临时数据目录。

import { spawn, spawnSync } from 'node:child_process'
import { once } from 'node:events'
import { readdirSync, readFileSync } from 'node:fs'
import { createServer } from 'node:net'
import { basename, join } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'

export const windows = process.platform === 'win32'
const ELEMENT = 'element-6066-11e4-a52e-4f735466cecf'
const PATIENCE = 20_000
/** 在一台机器上第一次启动 WebView2 时，磁盘慢的话要等很久。 */
export const SLOW_START = 90_000
/** 单次请求的上限。启动程序也在一次请求里完成，所以比其他等待更久。 */
const REQUEST_LIMIT = 60_000
/** 页面正在变化时，驱动会以这些理由拒绝点击。这时还没有点下去，可以再试。 */
const NOT_YET = ['element click intercepted', 'element not interactable', 'stale element reference']

/** 能操作的范围。对话框打开时，它后面的页面不接受操作。 */
const SCOPE = '(//dialog[@open] | //body[not(.//dialog[@open])])'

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
      const startedMs = Date.now()
      const child = start(program, [], { DEVDOCK_DEBUG_PORT: debug })
      desktop = { child, debug, startedMs }
      const ready = () => child.exitCode !== null || debuggable(debug)
      await until('WebView2 的调试端口', ready, SLOW_START).catch(error => {
        // 一个进程都没有，说明程序自己停在了更早的地方，不是 WebView2 慢。
        throw new Error(`${error.message}，这时有 ${engines(child.pid)} 个 WebView2 进程`)
      })
      if (child.exitCode !== null) throw new Error(`程序已退出，代码 ${child.exitCode}`)
      const seconds = Math.round((Date.now() - startedMs) / 1_000)
      if (seconds > 5) console.log(`WebView2 用了 ${seconds} 秒才启动`)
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
    const startedMs = desktop?.startedMs ?? Date.now()
    const { sessionId } = await request(base, 'POST', '/session', {
      capabilities: { alwaysMatch: capabilities },
    })
    const app = new App(`${base}/session/${sessionId}`, started.at(-1), desktop, startedMs, data)
    await app.see('DevDock')
    return app
  } catch (error) {
    for (const child of started) child.kill()
    if (!windows) end(data)
    throw error
  }
}

class App {
  #session
  #driver
  #desktop
  #exited
  #data
  #closed = false
  /** 开始启动程序的时刻。 */
  startedMs

  /** `desktop` 是由测试启动的程序。为空表示程序由驱动启动。 */
  constructor(session, driver, desktop, startedMs, data) {
    this.startedMs = startedMs
    this.#data = data
    this.#session = session
    this.#driver = driver
    this.#desktop = desktop
    const children = desktop ? [driver, desktop.child] : [driver]
    this.#exited = Promise.all(children.map(child => once(child, 'exit')))
  }

  /** 程序的进程号。只能在 Windows 上使用，Linux 上程序由驱动启动。 */
  get pid() {
    return this.#desktop.child.pid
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

  /**
   * 点击名称符合的控件。没有完全相同的，就找以它开头的，例如后面带数量的标签。
   *
   * 点下去之前先用这个控件调用 `before`，它可以作为脚本的参数。
   */
  async click(name, before = () => {}) {
    const text = literal(name)
    const kinds = 'self::button or self::summary or self::label or @role="option"'
    const controls = `${SCOPE}//*[${kinds}][not(@disabled)]`
    const paths = [
      `${controls}[@aria-label=${text} or normalize-space()=${text} or .//b[normalize-space()=${text}]]`,
      `${controls}[starts-with(normalize-space(), ${text})]`,
    ]
    const deadline = Date.now() + PATIENCE
    for (;;) {
      const id = await this.#find(`控件「${name}」`, paths)
      try {
        // 控件可能在页面里要往下翻的位置，WebKitWebDriver 自己不会滚动过去。
        await this.run('arguments[0].scrollIntoView({ block: "nearest" })', { [ELEMENT]: id })
        await before({ [ELEMENT]: id })
        return await this.#call('POST', `/element/${id}/click`, {})
      } catch (error) {
        if (!NOT_YET.includes(error.code) || Date.now() > deadline) throw error
      }
      await sleep(100)
    }
  }

  /** 在标签符合的输入框里写入文字，替换原来的内容。 */
  async fill(label, value) {
    const id = await this.#field(label, 'self::input or self::textarea')
    // 和用户一样，选中原来的文字再输入。驱动的清空操作不会通知 React，页面恰好在这时更新的话，
    // 原来的文字又会回来。
    await this.run('arguments[0].focus(); arguments[0].select()', { [ELEMENT]: id })
    // WebKitWebDriver 会丢掉换行字符，用回车键代替。
    const text = value.replaceAll('\n', '\uE007')
    await this.#call('POST', `/element/${id}/value`, { text })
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
      `${SCOPE}//*[${kind}][@aria-label=${text} or ancestor::label[starts-with(normalize-space(), ${text})]]`,
    ])
  }

  /** 等待文字出现在页面上。 */
  async see(text) {
    await this.#until(`文字「${text}」`, async () => (await this.text()).includes(text))
  }

  /** 等待文字符合 `pattern`，返回匹配的结果。 */
  shows(pattern) {
    return this.#until(`符合 ${pattern} 的文字`, async () => (await this.text()).match(pattern))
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

  /** 脚本的最后一个参数是回调，以它收到的值作为结果。 */
  wait(script, ...args) {
    return this.#call('POST', '/execute/async', { script, args })
  }

  async resize(width, height) {
    await this.#call('POST', '/window/rect', { width, height })
  }

  /** PNG 图像。 */
  async screenshot() {
    return Buffer.from(await this.#call('GET', '/screenshot'), 'base64')
  }

  /** 与点击窗口的关闭按钮相同。只能在 Windows 上使用，Linux 的驱动没有对应的操作。 */
  requestClose() {
    control(this.pid, 'close')
  }

  /** 与双击窗口的关闭按钮相同。只能在 Windows 上使用。 */
  requestCloseTwice() {
    control(this.pid, 'closeTwice')
  }

  /** 窗口没有收进托盘。只能在 Windows 上使用。 */
  visible() {
    return control(this.pid, 'visible') === 'True'
  }

  /** 正在显示的系统对话框有几个。只能在 Windows 上使用。 */
  systemDialogs() {
    return Number(control(this.pid, 'dialogs'))
  }

  /** 在标题为 `title` 的系统窗口里选定一个目录。只能在 Windows 上使用。 */
  async chooseFolder(title, path) {
    // 一直操作到窗口关闭为止。
    let chosen = false
    await this.#until(`在「${title}」里选定目录`, () => {
      try {
        onWindow(this.pid, title, choose(path))
        chosen = true
      } catch (error) {
        if (!error.message.includes('window not found')) throw error
        return chosen
      }
    })
  }

  /** 正常关闭窗口并等待程序退出。重复调用没有影响。 */
  async close() {
    if (this.#closed) return
    if (this.#desktop) {
      this.requestClose()
    } else {
      await this.#call('DELETE', '/window').catch(() => {})
      await this.#call('DELETE', '').catch(() => {})
    }
    await this.exited()
  }

  /** 等待程序退出。在那之后数据目录可以再次使用。 */
  async exited() {
    this.#closed = true
    this.#driver.kill()
    let exited = false
    this.#exited.then(() => {
      exited = true
    })
    try {
      await until('程序退出', () => exited)
      // 界面进程比程序晚一点结束，在那之前同一个数据目录不能再次使用。
      if (this.#desktop) {
        await until('界面进程退出', async () => !(await debuggable(this.#desktop.debug)))
      } else {
        await until('界面进程退出', () => end(this.#data))
      }
    } catch (error) {
      this.#desktop?.child.kill()
      throw error
    }
  }
}

/**
 * 强行结束用着这个数据目录的进程，返回是否一个都没有了。只用于 Linux。
 *
 * 程序由 WebKitWebDriver 启动，也由它强行结束，但它偶尔来不及做就退出了。留下来的程序会让下一次
 * 启动以为已经有一个在运行，于是直接退出。
 */
function end(data) {
  const left = readdirSync('/proc').filter(pid => {
    if (!/^\d+$/.test(pid)) return false
    try {
      const environment = readFileSync(`/proc/${pid}/environ`, 'utf8').split('\0')
      return environment.includes(`DEVDOCK_DATA_DIR=${data}`)
    } catch {
      // 刚刚退出，或者属于别的用户。
      return false
    }
  })
  for (const pid of left) {
    try {
      process.kill(pid, 'SIGKILL')
    } catch (error) {
      if (error.code !== 'ESRCH') throw error
    }
  }
  return left.length === 0
}

// 不用 taskkill：它会发给进程的每个顶层窗口，连同界面框架内部的隐藏窗口一起关掉。
const CLOSE = `
if (-not $user32::PostMessage($window, 0x10, [IntPtr]::Zero, [IntPtr]::Zero)) { throw 'not posted' }`

/** 对程序的主窗口可以做的事，只用于 Windows。 */
const ACTIONS = {
  close: CLOSE,
  closeTwice: CLOSE + CLOSE,
  visible: '$user32::IsWindowVisible($window)',
  dialogs: `
$self = $owner
$count = 0
$dialog = [IntPtr]::Zero
do {
  $dialog = $user32::FindWindowEx([IntPtr]::Zero, $dialog, '#32770', [NullString]::Value)
  [void]$user32::GetWindowThreadProcessId($dialog, [ref]$owner)
  if ($dialog -ne [IntPtr]::Zero -and $owner -eq $self) { $count += 1 }
} until ($dialog -eq [IntPtr]::Zero)
$count`,
  // 通过系统的辅助功能接口读出界面上的文字，和读屏软件看到的一样。
  text: `
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$root = [Windows.Automation.AutomationElement]::FromHandle($window)
$inside = [Windows.Automation.TreeScope]::Descendants
$names = $root.FindAll($inside, [Windows.Automation.Condition]::TrueCondition).Current.Name
[Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($names -join "\`n"))`,
}

/**
 * 在目录选择窗口里填写位置，再点确定。输入框的编号是 1152，确定按钮是 1。
 *
 * 第一次确定只是进到这个目录，输入框里换成它的名称，再确定一次才选定它。
 */
const choose = path => `
# 窗口准备好之后才显示。在那之前写进去的位置不算数，选定的会是它一开始所在的目录。
if (-not $user32::IsWindowVisible($window)) { throw 'not ready' }
$text = New-Object Text.StringBuilder 300
[void]$user32::SendDlgItemMessage($window, 1152, 0x0D, [IntPtr]300, $text)
switch ($text.ToString()) {
  '${path}' { throw 'still going there' }
  '${basename(path)}' { }
  default { [void]$user32::SendDlgItemMessage($window, 1152, 0x0C, [IntPtr]::Zero, '${path}') }
}
[void]$user32::PostMessage($window, 0x111, [IntPtr]1, [IntPtr]::Zero)`

/** 界面上的文字。正式版没有调试端口，只能这样看。 */
export function readWindow(pid) {
  return Buffer.from(control(pid, 'text'), 'base64').toString()
}

/** 对主窗口做一件事，返回它的输出。 */
export function control(pid, action) {
  return onWindow(pid, 'DevDock', ACTIONS[action])
}

/** 按标题和进程号找到窗口，再执行 `action`，返回它的输出。 */
function onWindow(pid, title, action) {
  return powershell(`
$ErrorActionPreference = 'Stop'
$user32 = Add-Type -PassThru -Namespace DevDock -Name User32 -MemberDefinition @'
[DllImport("user32.dll", CharSet = CharSet.Unicode)]
public static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, string type, string title);
[DllImport("user32.dll")]
public static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
[DllImport("user32.dll")]
public static extern bool PostMessage(IntPtr window, uint message, IntPtr w, IntPtr l);
[DllImport("user32.dll")]
public static extern bool IsWindowVisible(IntPtr window);
[DllImport("user32.dll", CharSet = CharSet.Unicode)]
public static extern IntPtr SendDlgItemMessage(IntPtr dialog, int id, uint message, IntPtr w, string l);
[DllImport("user32.dll", CharSet = CharSet.Unicode)]
public static extern IntPtr SendDlgItemMessage(IntPtr dialog, int id, uint message, IntPtr w, System.Text.StringBuilder l);
'@
$window = [IntPtr]::Zero
do {
  $window = $user32::FindWindowEx([IntPtr]::Zero, $window, [NullString]::Value, '${title}')
  if ($window -eq [IntPtr]::Zero) { throw 'window not found' }
  [uint32]$owner = 0
  [void]$user32::GetWindowThreadProcessId($window, [ref]$owner)
} until ($owner -eq ${pid})
${action}
`)
}

/** 资源管理器是否选中了 `path`。选中时顺便关掉那个窗口。只用于 Windows。 */
export function selectedInExplorer(path) {
  const result = powershell(`
$window = (New-Object -ComObject Shell.Application).Windows() | Where-Object {
  try { @($_.Document.SelectedItems())[0].Path -eq '${path}' } catch { $false }
}
if (-not $window) { exit }
# 程序会选两次。等第二次过去再关，否则又会打开一个窗口。
Start-Sleep -Seconds 1
$window.Quit()
'selected'`)
  return result === 'selected'
}

/** 执行一段 PowerShell，返回它的输出。 */
export function powershell(script) {
  const encoded = Buffer.from(script, 'utf16le').toString('base64')
  const options = { encoding: 'utf8' }
  const result = spawnSync('powershell', ['-NoProfile', '-EncodedCommand', encoded], options)
  if (result.status !== 0) throw new Error(`PowerShell 出错：${result.error ?? result.stderr}`)
  return result.stdout.trim()
}

/** 再启动一次程序。已经有一个在运行时，它只唤醒窗口，然后自己退出。 */
export async function launchAgain(data) {
  const child = spawn(program, [], { env: { ...process.env, DEVDOCK_DATA_DIR: data } })
  await once(child, 'exit')
}

/** 程序直接启动的 WebView2 进程有几个。 */
function engines(pid) {
  const filter = `Name = 'msedgewebview2.exe' AND ParentProcessId = ${pid}`
  return powershell(`@(Get-CimInstance Win32_Process -Filter "${filter}").Count`)
}

async function debuggable(port) {
  const options = { signal: AbortSignal.timeout(2_000) }
  return fetch(`http://127.0.0.1:${port}/json/version`, options).then(
    response => response.ok,
    () => false,
  )
}

async function request(base, method, path, body) {
  const response = await fetch(base + path, {
    method,
    headers: { 'content-type': 'application/json' },
    body: body && JSON.stringify(body),
    signal: AbortSignal.timeout(REQUEST_LIMIT),
  })
  const { value } = await response.json()
  if (response.ok) return value
  const error = new Error(`${method} ${path}：${value.error} ${value.message}`)
  throw Object.assign(error, { code: value.error })
}

/** 反复尝试，直到得到结果。页面更新期间元素可能失效，此时重新查找。 */
export async function until(description, attempt, patience = PATIENCE) {
  const deadline = Date.now() + patience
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

export async function freePort() {
  const server = createServer().listen(0, '127.0.0.1')
  await once(server, 'listening')
  const { port } = server.address()
  server.close()
  return port
}
