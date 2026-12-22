//! 临时脚本：在 Windows 上核对系统窗口的行为，把结果和截图写进日志，看完就删。
import { execFileSync, spawn } from 'node:child_process'
import { once } from 'node:events'
import { mkdtempSync, readdirSync, readFileSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'
import { control, launch, powershell, until } from './app.mjs'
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

/** 在后台执行一段脚本，返回取得输出的函数。 */
function background(script) {
  const encoded = Buffer.from(TOOLS + script, 'utf16le').toString('base64')
  const child = spawn('powershell', ['-NoProfile', '-EncodedCommand', encoded])
  let text = ''
  child.stdout.on('data', data => {
    text += data
  })
  child.stderr.on('data', data => {
    text += data
  })
  const ended = once(child, 'exit')
  return async () => {
    await ended
    return text
  }
}

/** 在 `window` 里找到名称包含 `part` 的控件，在它的中央点一下。 */
const CLICK = `
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
function Items($window) {
  $root = [Windows.Automation.AutomationElement]::FromHandle($window)
  $root.FindAll([Windows.Automation.TreeScope]::Descendants, [Windows.Automation.Condition]::TrueCondition)
}
function Click($window, $part, $right) {
  $item = Items $window | Where-Object { $_.Current.Name -like "*$part*" -and -not $_.Current.BoundingRectangle.IsEmpty } | Select-Object -First 1
  if (-not $item) { throw "no $part" }
  $at = $item.Current.BoundingRectangle
  [Look]::Click([int]($at.X + $at.Width / 2), [int]($at.Y + $at.Height / 2), $right)
}
function Overflow() {
  $flyout = [Look]::Find(0, 'TopLevelWindowForOverflowXamlIsland', '')
  if ($flyout -eq [IntPtr]::Zero) {
    Click ([Look]::Find(0, 'Shell_TrayWnd', '')) 'Hidden Icons' $false
    Start-Sleep -Milliseconds 1500
    $flyout = [Look]::Find(0, 'TopLevelWindowForOverflowXamlIsland', '')
  }
  $flyout
}
`

/** 收起三次窗口之后，从托盘菜单退出。 */
async function tray() {
  theme(true)
  const workspace = new Workspace()
  let app
  const hide = async () => {
    app.requestClose()
    await app.see('还有任务在运行')
    await app.click('留在后台运行')
    await until('窗口收起', () => !app.visible())
    await sleep(1_500)
  }
  const look = (name, script) =>
    tool(`${CLICK}
try {
${script}
} finally { [Look]::SaveScreen('${file(`tray-${name}`)}') }`)
  try {
    app = await launch(workspace.data)
    await app.click('打开样例')
    await app.click('HarborAPI')
    await app.click('任务与服务')
    await app.click('启动…')
    await app.click('启动')
    await app.see('已就绪')
    for (const _ of [1, 2]) {
      await hide()
      tool(`${CLICK}
Click (Overflow) 'DevDock' $false; Start-Sleep -Milliseconds 1500`)
      await until('点图标后窗口出现', () => app.visible())
    }
    await hide()
    look('menu', `Click (Overflow) 'DevDock' $true; Start-Sleep -Milliseconds 1500`)
    // 菜单里的最后一项是「退出」。
    look('quit', `[Look]::Key(0x26); [Look]::Key(0x0D); Start-Sleep -Milliseconds 4000`)
    await app.see('还有任务在运行')
    console.log('系统对话框', app.systemDialogs())
    await app.click('停止并退出')
    await app.exited()
    console.log('从托盘菜单退出成功')
  } finally {
    flush()
    await app?.close()
    await workspace.remove()
  }
}

/** 比较几种在资源管理器里选中文件的办法。 */
function reveal(offset) {
  theme(true)
  console.log(
    tool(`
$shell = New-Object -ComObject Shell.Application
function Selected {
  @($shell.Windows() | ForEach-Object {
    try { @($_.Document.SelectedItems() | ForEach-Object { $_.Path }) -join ',' } catch { 'not ready' }
  }) -join ' ; '
}
function CloseAll {
  $shell.Windows() | ForEach-Object { $_.Quit() }
  foreach ($_ in 1..100) { if ($shell.Windows().Count -eq 0) { break }; Start-Sleep -Milliseconds 100 }
  Start-Sleep -Milliseconds 500
}
function Reveal($method, $target) {
  switch ($method) {
    'absolute' { [Look]::Reveal($target, $false, 1) }
    'child' { [Look]::Reveal($target, $true, 1) }
    'twice' { [Look]::Reveal($target, $false, 2) }
    'explorer' { Start-Process explorer.exe ('/select,"' + $target + '"'); ' started' }
  }
}
function Attempt($name, $method, $target) {
  $clock = [Diagnostics.Stopwatch]::StartNew()
  $call = Reveal $method $target
  $called = $clock.ElapsedMilliseconds
  $when = 'NEVER'
  while ($clock.ElapsedMilliseconds -lt $called + 6000) {
    if ((Selected) -eq $target) { $when = [string]$clock.ElapsedMilliseconds + ' ms'; break }
    Start-Sleep -Milliseconds 50
  }
  Start-Sleep -Milliseconds 1000
  $stable = (Selected) -eq $target
  '{0,-14} {1,-9} call{2}, selected {3}, stable {4}, windows {5}' -f $name, $method, $call, $when, $stable, $shell.Windows().Count
  if (-not $stable) { '    ' + (Selected) }
}
function Folder($name, $count) {
  $dir = 'C:\\dev\\reveal\\' + $name
  [void](New-Item -ItemType Directory $dir)
  foreach ($i in 1..$count) { [IO.File]::WriteAllText($dir + '\\' + $i.ToString('D5') + '.txt', 'x') }
  $dir
}
$methods = 'absolute', 'child', 'explorer', 'twice'
foreach ($round in 0..5) {
  foreach ($i in 0..3) {
    $method = $methods[($i + $round + ${offset}) % 4]
    $dir = Folder "$round-$method" 5
    Attempt "round $round" $method ($dir + '\\00003.txt')
    CloseAll
  }
}
foreach ($method in $methods) {
  $dir = Folder "many-$method" 5000
  Attempt 'many files' $method ($dir + '\\03000.txt')
  CloseAll
}
foreach ($method in $methods) {
  $dir = Folder "again-$method" 5
  Attempt 'open' $method ($dir + '\\00002.txt')
  Attempt 'open again' $method ($dir + '\\00004.txt')
  CloseAll
}
foreach ($method in $methods) {
  $dir = Folder "a, b&c=d;e %TEMP% 'x' (旧) 目录-$method" 3
  $odd = $dir + "\\图, a&b=c;%TEMP% 'x' (旧).txt"
  [IO.File]::WriteAllText($odd, 'x')
  Attempt 'odd name' $method $odd
  CloseAll
}
`),
  )
}

/** 目录选择窗口打开之后，输入框里先后是什么。 */
async function dialog() {
  theme(true)
  const workspace = new Workspace()
  for (const name of ['第一个', '第二个', '第三个', 'four']) {
    workspace.write(`${name}/说明-${name}/README.md`, '# x\n')
  }
  let app
  try {
    app = await launch(workspace.data)
    for (const _ of [1, 2]) {
      const report = background(`
$window = [IntPtr]::Zero
'watching'
while ($window -eq [IntPtr]::Zero) { $window = [Look]::Find(0, '#32770', '选择要管理的工作区'); Start-Sleep -Milliseconds 5 }
$clock = [Diagnostics.Stopwatch]::StartNew()
$last = $null
while ($clock.ElapsedMilliseconds -lt 6000) {
  $edit = [Look]::Child($window, 1152)
  $now = if ($edit -eq [IntPtr]::Zero) { 'no edit' } else { '[' + [Look]::Text($edit) + ']' }
  if ($now -ne $last) { '{0} ms {1}' -f $clock.ElapsedMilliseconds, $now; $last = $now }
  Start-Sleep -Milliseconds 5
}
[Look]::Press($window, 2)`)
      await sleep(6_000)
      await app.click('添加工作区')
      console.log(await report())
    }
    for (const name of ['第一个', '第二个', '第三个', 'four']) {
      await app.click('DevDock')
      await app.click('添加工作区')
      const started = Date.now()
      await app.chooseFolder('选择要管理的工作区', join(workspace.path, name))
      await app.see(`说明-${name}`)
      console.log(`选定 ${name}，用了 ${Date.now() - started} 毫秒`)
    }
  } finally {
    flush()
    await app?.close()
    await workspace.remove()
  }
}

powershell(`
try { Set-DisplayResolution -Width 1920 -Height 1080 -Force } catch { [Console]::Error.WriteLine($_) }`)
const modes = {
  tray: () => step('托盘', tray),
  'reveal-1': () => step('定位文件', () => reveal(0)),
  'reveal-2': () => step('定位文件', () => reveal(2)),
  'dialog-1': () => step('目录窗口', dialog),
  'dialog-2': () => step('目录窗口', dialog),
}
await modes[process.argv[2]]()
void control
