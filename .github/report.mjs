// 用法：node .github/report.mjs <标题> <程序> [参数...]
// 照常运行程序。失败时把输出的末尾写成注解，在 PR 的检查页就能看到原因，不必下载日志。
import { spawn } from 'node:child_process'

const KEEP = 24_000
// 单条注解最多 4096 个字符，每一步最多 10 条。
const CHUNK = 3_000
const NOISE = /^ *(Compiling|Downloaded|Downloading|Checking|Running) |\.\.\. ok$/

const [title, program, ...args] = process.argv.slice(2)
const child = spawn(program, args, { stdio: ['ignore', 'pipe', 'pipe'] })
let output = ''
for (const [from, to] of [
  [child.stdout, process.stdout],
  [child.stderr, process.stderr],
]) {
  from.setEncoding('utf8')
  from.on('data', text => {
    to.write(text)
    output = (output + text).slice(-20 * KEEP)
  })
}

child.on('error', error => {
  console.log(`::error title=${title} 无法运行::${error.message}`)
  process.exitCode = 1
})
child.on('exit', code => {
  process.exitCode = code ?? 1
  // 它留下的进程可能还占着输出，所以最多再等几秒。
  const leftBehind = setTimeout(() => {
    child.stdout.destroy()
    child.stderr.destroy()
  }, 5_000)
  child.on('close', () => {
    clearTimeout(leftBehind)
    if (code !== 0) annotate()
  })
})

function annotate() {
  const text = output
    .split(/\r?\n/)
    .filter(line => !NOISE.test(line))
    .join('\n')
    .slice(-KEEP)
  for (let start = 0, part = 1; start < text.length; start += CHUNK, part += 1) {
    const chunk = text
      .slice(start, start + CHUNK)
      .replaceAll('%', '%25')
      .replaceAll('\n', '%0A')
    console.log(`::error title=${title} 失败（${part}）::${chunk}`)
  }
}
