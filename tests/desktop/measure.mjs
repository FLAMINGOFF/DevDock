//! 用真实窗口测量设计稿里的性能目标，结果以表格输出。
//!
//! 用法：node tests/desktop/measure.mjs [次数]，冷启动需要管理员权限。
//!
//! 工作区现场生成：100 个 Git 仓库，每个 1,000 个文件，全部允许读取。这里只报告数字，不判断是否
//! 达标，因为结果取决于机器。

import { execFileSync } from 'node:child_process'
import { appendFileSync, cpSync, writeFileSync } from 'node:fs'
import { cpus, totalmem, version } from 'node:os'
import { join } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'
import { launch, powershell, windows } from './app.mjs'
import { Workspace } from './workspace.mjs'

const PROJECTS = 100
const FOLDERS = 20
const FILES = 50
const repeat = Number(process.argv[2] ?? 30)

/** 在搜索框里输入文字，返回到出现预期结果为止的毫秒数。 */
const SEARCH = `
  const [text, expected, done] = arguments
  const input = document.querySelector('input[type=search]')
  const started = performance.now()
  const watch = new MutationObserver(() => {
    if (!document.querySelector('[role=option]')?.textContent.includes(expected)) return
    watch.disconnect()
    done(performance.now() - started)
  })
  watch.observe(document.body, { childList: true, subtree: true, characterData: true })
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(input, text)
  input.dispatchEvent(new Event('input', { bubbles: true }))
`
/** 等待文字出现，返回当时的时刻。 */
const APPEARS = `
  const [text, done] = arguments
  const watch = new MutationObserver(check)
  watch.observe(document.body, { childList: true, subtree: true, characterData: true })
  function check() {
    if (!document.body.innerText.includes(text)) return
    watch.disconnect()
    done(Date.now())
  }
  check()
`
/** 窗口开始载入页面的时刻，和项目可以点击的时刻。 */
const SHOWN = `
  const [mark] = performance.getEntriesByName('projects')
  return [performance.timeOrigin, performance.timeOrigin + mark.startTime]
`

/** 取得权限之后，依次写出改动过的页面、清空备用列表。 */
const DROP_CACHE = `
$ErrorActionPreference = 'Stop'
Add-Type -Namespace DevDock -Name Cache -MemberDefinition @'
[StructLayout(LayoutKind.Sequential, Pack = 1)]
public struct Privileges { public uint Count; public long Id; public uint Attributes; }
[DllImport("advapi32.dll")]
public static extern bool OpenProcessToken(IntPtr process, uint access, out IntPtr token);
[DllImport("advapi32.dll", CharSet = CharSet.Unicode)]
public static extern bool LookupPrivilegeValue(string system, string name, out long id);
[DllImport("advapi32.dll")]
public static extern bool AdjustTokenPrivileges(
  IntPtr token, bool disable, ref Privileges state, uint size, IntPtr previous, IntPtr length);
[DllImport("ntdll.dll")]
public static extern int NtSetSystemInformation(int kind, ref int command, int size);
'@
$token = [IntPtr]::Zero
[void][DevDock.Cache]::OpenProcessToken((Get-Process -Id $PID).Handle, 0x28, [ref]$token)
$id = [long]0
[void][DevDock.Cache]::LookupPrivilegeValue($null, 'SeProfileSingleProcessPrivilege', [ref]$id)
$state = New-Object 'DevDock.Cache+Privileges' -Property @{ Count = 1; Id = $id; Attributes = 2 }
$none = [IntPtr]::Zero
[void][DevDock.Cache]::AdjustTokenPrivileges($token, $false, [ref]$state, 0, $none, $none)
foreach ($command in 3, 4) {
  $status = [DevDock.Cache]::NtSetSystemInformation(80, [ref]$command, 4)
  if ($status -ne 0) { throw "0x{0:X8}" -f $status }
}
`

const names = Array.from({ length: PROJECTS }, (_, index) => `service-${padded(index + 1, 3)}`)
const rows = []
const workspace = new Workspace()
let app
try {
  await measure()
} finally {
  await app?.close()
  await workspace.remove()
}

async function measure() {
  console.log('正在生成工作区…')
  const heads = generate()
  workspace.register(...names)

  console.log('正在测量启动…')
  add('第一次启动到项目可以点击', [(await start()).shown])
  const [cold, warm] = [[], []]
  for (let count = 0; count < repeat; count += 1) {
    await app.close()
    dropFileCache()
    cold.push(await start())
    await app.close()
    warm.push(await start())
  }
  for (const [name, runs] of [
    ['冷启动', cold],
    ['热启动', warm],
  ]) {
    const at = stage => runs.map(run => run[stage])
    add(`${name}到项目可以点击`, at('shown'), 1_000)
    // 这两步之间是 WebView2 自己的启动。
    if (windows) add(`${name}，其中到 WebView2 的进程出现`, at('engine'))
    add(`${name}，其中到窗口开始载入页面`, at('page'))
  }

  console.log('正在测量查找和刷新…')
  await everyday(names[0], heads, '')
  await flood(names.at(-1))
  await everyday(names[1], heads, '，同时有任务不停输出')
  report()

  await open(names.at(-1))
  await app.click('任务与服务')
  await app.click('停止')
  await app.see('已停止')
}

/** 启动程序，返回到达各个阶段分别用了多少毫秒。 */
async function start() {
  app = await launch(workspace.data)
  await app.see(names[0])
  const [page, shown] = await app.run(SHOWN)
  const since = at => at - app.startedMs
  return { engine: since(engineStarted()), page: since(page), shown: since(shown) }
}

/** WebView2 的第一个进程出现的时刻。只能在 Windows 上取得。 */
function engineStarted() {
  if (!windows) return Number.NaN
  const filter = `Name = 'msedgewebview2.exe' AND ParentProcessId = ${app.pid}`
  return Number(
    powershell(`
$ErrorActionPreference = 'Stop'
$engine = Get-CimInstance Win32_Process -Filter "${filter}" | Sort-Object CreationDate
([DateTimeOffset]@($engine)[0].CreationDate).ToUnixTimeMilliseconds()
`),
  )
}

/** 清空系统缓存的文件内容，下一次启动要重新读盘。 */
function dropFileCache() {
  if (windows) {
    powershell(DROP_CACHE)
  } else {
    execFileSync('sync')
    writeFileSync('/proc/sys/vm/drop_caches', '3')
  }
}

/** 按名称和短号查找，再改动 `project` 里的文件，等待状态刷新。 */
async function everyday(project, heads, note) {
  const found = []
  for (let count = 0; count < repeat; count += 1) {
    const index = (count * 37) % PROJECTS
    for (const text of [names[index], heads[index]]) {
      found.push(await app.wait(SEARCH, text, names[index]))
    }
  }
  add(`按名称或短号查找${note}`, found, 100)

  await open(project)
  await app.see('无改动')
  const refreshed = []
  for (let count = 1; count <= repeat; count += 1) {
    const seen = app.wait(APPEARS, `未暂存 ${count}`)
    // 等页面开始观察，再改动文件。
    await sleep(200)
    workspace.write(`${project}/${file(count % FOLDERS, count % FILES)}`, `第 ${count} 次改动\n`)
    const changed = Date.now()
    refreshed.push((await seen) - changed)
  }
  add(`改动文件到状态刷新${note}`, refreshed, 2_000)
}

/** 运行一个不停输出日志的任务。 */
async function flood(project) {
  workspace.install(`${project}/bin/harbor.exe`)
  await open(project)
  await app.click('任务与服务')
  await app.click('新建任务')
  await app.fill('名称', '持续输出')
  await app.click('常驻服务')
  await app.fill('程序位置', 'bin/harbor.exe')
  await app.fill('参数', 'flood')
  await app.click('保存')
  await app.click('启动…')
  await app.click('启动')
  await app.see('out ')
}

async function open(project) {
  await app.wait(SEARCH, project, project)
  await app.click(project)
  await app.see('Git 仓库')
}

/** 生成全部仓库，返回各自的提交短号。 */
function generate() {
  const [template, ...others] = names
  for (let folder = 0; folder < FOLDERS; folder += 1) {
    for (let index = 0; index < FILES; index += 1) {
      const path = file(folder, index)
      workspace.write(`${template}/${path}`, `${path}\n`.repeat(20))
    }
  }
  workspace.write(`${template}/go.mod`, 'module example.invalid/service\n')
  workspace.init(template)
  const heads = [workspace.commit(template, template)]
  for (const name of others) {
    const options = { recursive: true }
    cpSync(join(workspace.path, template), join(workspace.path, name), options)
    workspace.git(name, 'commit', '-q', '--allow-empty', '-m', name)
    // 复制之后索引里的时间对不上，先更新，否则每次查询都要重读全部文件。
    workspace.git(name, 'update-index', '-q', '--refresh')
    heads.push(workspace.git(name, 'rev-parse', '--short=7', 'HEAD'))
  }
  return heads
}

function file(folder, index) {
  return `src/${padded(folder, 2)}/file-${padded(index, 2)}.txt`
}

function padded(number, width) {
  return String(number).padStart(width, '0')
}

function add(name, values, target = '') {
  const sorted = [...values].sort((a, b) => a - b)
  const at = share => Math.round(sorted[Math.ceil(share * sorted.length) - 1])
  rows.push([name, values.length, at(0.5), at(0.95), at(1), target])
}

function report() {
  const cores = cpus()
  const text = [
    `- 系统：${version()}`,
    `- 处理器：${cores[0]?.model.trim()}，${cores.length} 个逻辑核心`,
    `- 内存：${Math.round(totalmem() / 2 ** 30)} GB`,
    `- Git：${workspace.git('.', 'version')}`,
    `- 工作区：${PROJECTS} 个仓库，共 ${PROJECTS * FOLDERS * FILES} 个文件`,
    '',
    '| 操作（毫秒） | 次数 | 中位数 | P95 | 最大 | 目标 P95 |',
    '| --- | --- | --- | --- | --- | --- |',
    ...rows.map(cells => `| ${cells.join(' | ')} |`),
    '',
  ].join('\n')
  console.log(text)
  if (process.env.GITHUB_STEP_SUMMARY) appendFileSync(process.env.GITHUB_STEP_SUMMARY, text)
}
