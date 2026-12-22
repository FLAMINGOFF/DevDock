//! 临时脚本：在 Windows 上逐屏截图，用 base64 写进日志，看完就删。
import { execFileSync } from 'node:child_process'
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'
import { control, launch, powershell, readWindow, until } from './app.mjs'
import { Workspace } from './workspace.mjs'

const folder = mkdtempSync(join(tmpdir(), 'look-'))
const TOOLS = `
$ErrorActionPreference = 'Stop'
try { [Console]::OutputEncoding = [Text.Encoding]::UTF8 } catch { }
Add-Type -Path '${join(import.meta.dirname, 'look.cs')}' -ReferencedAssemblies System.Drawing, System.Windows.Forms
[void][Look]::SetProcessDPIAware()
`
const tool = script => powershell(TOOLS + script)
const file = name => join(folder, `${name}.png`)

function flush() {
  for (const name of readdirSync(folder).sort()) {
    const text = readFileSync(join(folder, name)).toString('base64')
    for (let at = 0; at < text.length; at += 4000)
      console.log(`PNG ${name} ${text.slice(at, at + 4000)}`)
    rmSync(join(folder, name))
  }
}

async function step(name, action) {
  console.log(`== ${name}`)
  try {
    await action()
  } catch (error) {
    console.log(`!! ${name}：${error.message}`)
  }
  flush()
}

function theme(light) {
  const key = 'HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize'
  for (const name of ['AppsUseLightTheme', 'SystemUsesLightTheme']) {
    execFileSync('reg', ['add', key, '/v', name, '/t', 'REG_DWORD', '/d', light ? '1' : '0', '/f'])
  }
}

const DROP_CACHE = readFileSync(join(import.meta.dirname, 'measure.mjs'), 'utf8').match(
  /const DROP_CACHE = `([\s\S]*?)`\n/,
)[1]

const FRAMES = `
  const { readFileSync } = await import('node:fs')
  console.log('SCRIPT ' + Buffer.from(script.join('\\n')).toString('base64'))
  for (const index of script.keys()) {
    const text = readFileSync(join(folder, index + '.png')).toString('base64')
    for (let at = 0; at < text.length; at += 4000) {
      console.log('PNG demo-' + index + '.png ' + text.slice(at, at + 4000))
    }
  }`

/** 看启动期间窗口里是什么颜色。 */
async function startup(name, program, light) {
  theme(light)
  const data = mkdtempSync(join(tmpdir(), 'devdock-'))
  process.env.DEVDOCK_DATA_DIR = data
  // 先启动一次，建立 WebView2 的数据目录。
  for (const round of ['first', 'cold']) {
    powershell(DROP_CACHE)
    const report = tool(`[Look]::Watch('${program}', '${join(folder, `${name}-${round}-`)}', 14)`)
    console.log(`-- ${name} ${round}\n${report}`)
    const pid = Number(report.match(/pid (\d+)/)[1])
    control(pid, 'close')
    await sleep(3_000)
  }
  delete process.env.DEVDOCK_DATA_DIR
  rmSync(data, { recursive: true, force: true, maxRetries: 20, retryDelay: 200 })
}

/** 按样例走一遍，逐屏截图。 */
async function tour(prefix, light, full) {
  theme(light)
  const workspace = new Workspace()
  let app
  const shot = async name => {
    await sleep(400)
    writeFileSync(file(`${prefix}-${name}`), await app.screenshot())
    flush()
  }
  try {
    app = await launch(workspace.data)
    await app.see('从上次停下的地方继续')
    console.log(
      await app.run(
        'return JSON.stringify({ size: [innerWidth, innerHeight], ratio: devicePixelRatio, agent: navigator.userAgent, dark: matchMedia("(prefers-color-scheme: dark)").matches })',
      ),
    )
    await app.click('设置')
    await app.see('Git 程序').catch(() => {})
    await shot('01-settings')
    await app.click('DevDock')
    tool(`[Look]::Save([Look]::Find(${app.pid}, '', 'DevDock'), '${file(`${prefix}-02-window`)}')`)
    flush()
    await app.click('打开样例')
    await app.see('HarborAPI')
    await shot('03-sample')
    await app.click('HarborAPI')
    await app.see('第六轮验收报告')
    await shot('04-project')
    await app.click('第六轮验收报告')
    await app.click('第六轮验收报告.md')
    await app.see('# 第六轮验收报告')
    await shot('05-material')
    await app.click('第四轮验收报告')
    await app.click('与当前版本比较')
    await app.see('个文件发生变化')
    await shot('06-compare')
    await app.click('任务与服务')
    await shot('07-tasks')
    await app.click('启动…')
    await app.see('只运行你信任的代码')
    await shot('08-start')
    await app.click('启动')
    await app.see('已就绪')
    await shot('09-ready')
    if (full) {
      await app.click('新建任务')
      await app.click('常驻服务')
      await app.click('用 HTTP 检查服务是否就绪')
      await shot('10-editor')
      await app.click('取消')
      await app.click('演示服务（启动较慢）')
      await app.click('启动…')
      await app.see('改用')
      await shot('11-conflict')
      await app.click('取消')
    }
    await app.click('保存位置')
    await app.fill('下一步', '核对重启后的健康检查结果')
    await shot('12-bookmark')
    await app.click('保存')
    await app.see('已保存 · 核对重启后的健康检查结果')
    await app.click('DevDock')
    await app.see('继续上次的工作')
    await shot('13-home')
    await app.click('继续')
    await app.see('回到这个位置')
    await shot('14-resume')
    if (full) {
      await app.click('本地改动').catch(() => {})
      await app.click('workspace')
      await app.see('扫描结果')
      await shot('15-scan')
      app.requestClose()
      await app.see('还有任务在运行')
      await shot('16-exit')
      await app.click('取消')
      await app.resize(420, 700)
      await app.click('DevDock')
      await shot('17-narrow-home')
      await app.pick('切换项目', 'HarborAPI')
      await app.see('第六轮验收报告')
      await shot('18-narrow-project')
      await app.click('任务与服务')
      await shot('19-narrow-tasks')
      await app.resize(1180, 780)
    } else {
      await app.click('HarborAPI')
    }
    await app.click('任务与服务')
    await app.click('演示服务')
    await app.click('停止')
    await app.see('已停止')
  } catch (error) {
    console.log(`!! ${error.message}`)
    await shot('error').catch(() => {})
  } finally {
    await app?.close().catch(error => console.log(`!! 关闭：${error.message}`))
    await workspace.remove()
  }
}

/** 等到类名和标题符合的窗口出现，再执行 `script`。 */
const onWindow = (type, part, script) =>
  tool(`
$window = [IntPtr]::Zero
foreach ($_ in 1..60) {
  $window = [Look]::Find(0, '${type}', '${part}')
  if ($window -ne [IntPtr]::Zero) { break }
  Start-Sleep -Milliseconds 250
}
if ($window -eq [IntPtr]::Zero) { throw 'window not found' }
Start-Sleep -Milliseconds 1500
'title ' + [Look]::Text($window)
${script}`)

/** 目录选择、程序选择、资源管理器和编辑器。 */
async function native() {
  theme(true)
  const workspace = new Workspace()
  workspace.write('笔记 (旧)/想法.md', '# 想法\n')
  workspace.write('笔记 (旧)/图.png', 'x')
  const choose = (title, id, path) =>
    onWindow(
      '#32770',
      title,
      `[Look]::Write([Look]::Child($window, ${id}), '${path}')
[Look]::SaveScreen('${file(`native-${id}`)}')
[Look]::Press($window, 1)`,
    )
  const seen = (name, type, part) =>
    console.log(
      onWindow(
        type,
        part,
        `[Look]::SaveScreen('${file(`native-${name}`)}')\n[Look]::Close($window)`,
      ),
    )
  let app
  try {
    app = await launch(workspace.data)
    await app.click('添加工作区')
    choose('选择要管理的工作区', 1152, workspace.path)
    await app.see('扫描结果')
    await app.click('把 笔记 (旧) 登记为项目')
    await app.click('笔记 (旧)')
    await app.click('在文件管理器中显示 图.png')
    seen('reveal', 'CabinetWClass', '笔记')
    await app.click('打开目录')
    seen('folder', 'CabinetWClass', '笔记')
    await app.click('设置')
    await app.click('指定其他编辑器…')
    choose('选择编辑器程序', 1148, 'C:\\Windows\\System32\\notepad.exe')
    await app.see('notepad.exe')
    await app.click('笔记 (旧)')
    await app.click('想法.md')
    await app.see('# 想法')
    await app.run('document.querySelector(".preview .act").click()')
    seen('editor', '', '想法.md')
  } catch (error) {
    tool(`[Look]::SaveScreen('${file('native-error')}')`)
    throw error
  } finally {
    flush()
    await app?.close()
    await workspace.remove()
  }
}

/** 走一遍安装向导和卸载向导。 */
async function wizard() {
  const bundle = join(import.meta.dirname, '../../src-tauri/target/release/bundle/nsis')
  const [setup] = readdirSync(bundle).filter(name => name.endsWith('-setup.exe'))
  const walk = (start, prefix) => `
${start}
foreach ($page in 1..9) {
  $dialog = [IntPtr]::Zero
  foreach ($_ in 1..40) {
    $dialog = [Look]::Find(0, '#32770', 'DevDock')
    if ($dialog -ne [IntPtr]::Zero) { break }
    Start-Sleep -Milliseconds 250
  }
  if ($dialog -eq [IntPtr]::Zero) { 'no more pages'; break }
  Start-Sleep -Milliseconds 700
  "-- page $page"
  [Look]::Tree($dialog)
  [Look]::Save($dialog, '${join(folder, prefix)}' + $page + '.png')
  foreach ($_ in 1..240) {
    if ([Look]::Enabled($dialog, 1)) { break }
    Start-Sleep -Milliseconds 250
  }
  [Look]::Press($dialog, 1)
  Start-Sleep -Milliseconds 700
}`
  console.log(tool(walk(`Start-Process '${join(bundle, setup)}'`, 'setup-')))
  flush()
  const pid = () =>
    Number(powershell('(Get-Process devdock -ErrorAction SilentlyContinue).Id') || 0)
  await until('向导启动程序', pid)
  await until('首页', () => readWindow(pid()).includes('打开样例'), 90_000)
  await sleep(1_000)
  tool(`[Look]::SaveScreen('${file('installed')}')`)
  flush()
  await sleep(10_000)
  tool(`[Look]::SaveScreen('${file('installed-later')}')`)
  flush()
  console.log(readWindow(pid()))
  control(pid(), 'close')
  await until('程序退出', () => pid() === 0)
  const installed = join(process.env.LOCALAPPDATA, 'DevDock')
  const data = join(process.env.LOCALAPPDATA, 'io.github.flamingoff.devdock')
  console.log(readdirSync(installed), readdirSync(data))
  console.log(tool(walk(`Start-Process '${join(installed, 'uninstall.exe')}'`, 'remove-')))
  console.log('程序目录还在', existsSync(installed), '数据目录还在', existsSync(data))
}

powershell(`
try { Set-DisplayResolution -Width 1920 -Height 1080 -Force } catch { [Console]::Error.WriteLine($_) }`)
console.log(
  powershell(`
Add-Type -AssemblyName System.Windows.Forms
'屏幕 ' + [Windows.Forms.Screen]::PrimaryScreen.Bounds`),
)
const built = join(import.meta.dirname, '../../src-tauri/target/debug')
const modes = {
  wizard: () => step('安装向导', wizard),
  native: () => step('系统窗口', native),
  light: () => step('浅色', () => tour('light', true, true)),
  dark: () => step('深色', () => tour('dark', false, false)),
  async startup() {
    for (const light of [true, false]) {
      for (const version of ['before', 'after']) {
        const name = `${version}-${light ? 'light' : 'dark'}`
        await step(name, () => startup(name, join(built, `${version}.exe`), light))
      }
    }
  },
  // 演示脚本照常运行，只把合成动画换成输出每一帧。
  async demo() {
    theme(true)
    const target = join(import.meta.dirname, 'demo-frames.mjs')
    const script = readFileSync(join(import.meta.dirname, 'demo.mjs'), 'utf8')
    const source = script.replaceAll('\r\n', '\n')
    const changed = source.replace('\n  compose()\n}', `\n${FRAMES}\n}`)
    if (changed === source) throw new Error('没有替换')
    writeFileSync(target, changed)
    await step('演示', () => import('./demo-frames.mjs'))
  },
}
await modes[process.argv[2]]()
