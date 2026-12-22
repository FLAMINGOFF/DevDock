// 用法：node tests/review.mjs rust | ui
// 原样运行 PR #1 复审报告附带的 29 个补充用例。
//
// 用例和报告放在一起。它们依赖仓库的测试夹具，所以运行时临时放进各自的测试目录，结束后删掉。
import { spawn } from 'node:child_process'
import { copyFileSync, existsSync, readdirSync, rmSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { stripVTControlCharacters } from 'node:util'

const root = resolve(import.meta.dirname, '..')
const review = join(root, 'docs/reviews/pr-1-3603026')
const windows = process.platform === 'win32'

const SUITES = {
  rust: {
    folder: 'src-tauri/tests',
    // 目录只改大小写的那一个用例只能在 Windows 上运行。
    expected: windows ? 24 : 23,
    run: runRust,
  },
  ui: { folder: 'ui/src/test', expected: 5, run: runInterface },
}

const suite = SUITES[process.argv[2]]
if (!suite) {
  console.error('用法：node tests/review.mjs rust | ui')
  process.exit(2)
}

// 按下 Ctrl+C 时，正在运行的测试会先退出，之后仍要删掉临时放进去的文件。
process.on('SIGINT', () => {})
const placed = []
try {
  const names = readdirSync(join(review, suite.folder)).sort()
  for (const name of names) {
    const target = join(root, suite.folder, name)
    if (existsSync(target)) throw new Error(`已有同名文件，没有覆盖它：${target}`)
    copyFileSync(join(review, suite.folder, name), target)
    placed.push(target)
  }
  const passed = await suite.run(names)
  if (passed !== suite.expected) {
    throw new Error(`应当通过 ${suite.expected} 个用例，实际通过 ${passed} 个。`)
  }
  console.log(`补充用例全部通过，共 ${passed} 个。`)
} catch (error) {
  console.error(error.message)
  process.exitCode = 1
} finally {
  for (const file of placed) rmSync(file, { force: true })
}

async function runRust(names) {
  const manifest = ['--locked', '--manifest-path', 'src-tauri/Cargo.toml']
  await run('cargo', ['build', ...manifest, '--example', 'scan'])
  const query = ['metadata', ...manifest, '--no-deps', '--format-version=1']
  const { target_directory: target } = JSON.parse(await run('cargo', query, { quiet: true }))
  // 有一个用例检查示例命令行，没有这个变量就会跳过。
  const example = join(target, 'debug/examples', windows ? 'scan.exe' : 'scan')
  const files = names.flatMap(name => ['--test', name.replace(/\.rs$/, '')])
  const output = await run(
    'cargo',
    ['test', ...manifest, '--no-fail-fast', ...files, '--', '--test-threads=3'],
    { env: { DEVDOCK_REVIEW_EXAMPLE: example } },
  )
  const counts = output.matchAll(/^test result: ok\. (\d+) passed/gm)
  return [...counts].reduce((total, [, count]) => total + Number(count), 0)
}

async function runInterface() {
  const vitest = 'node_modules/vitest/vitest.mjs'
  const output = await run(process.execPath, [vitest, 'run', '--root', 'ui', '.review.test.tsx'])
  return Number(output.match(/^\s*Tests\s+(\d+) passed \(\d+\)/m)?.[1] ?? 0)
}

/** 照常显示输出，并返回标准输出的内容。退出码不是零时抛出错误。 */
function run(program, args, { env = {}, quiet = false } = {}) {
  return new Promise((done, fail) => {
    const child = spawn(program, args, {
      cwd: root,
      env: { ...process.env, ...env },
      stdio: ['ignore', 'pipe', 'inherit'],
    })
    let output = ''
    child.stdout.setEncoding('utf8')
    child.stdout.on('data', text => {
      if (!quiet) process.stdout.write(text)
      output += text
    })
    child.on('error', fail)
    child.on('close', code => {
      if (code === 0) done(stripVTControlCharacters(output))
      else fail(new Error(`${program} ${args[0]} 没有通过，退出码 ${code}。`))
    })
  })
}
