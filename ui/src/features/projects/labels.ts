import type { Marker, MissingKind, SkipReason } from '../../bridge/types'

export const MARKERS: Record<Marker, string> = {
  git: 'Git',
  go: 'Go',
  node: 'Node.js',
  rust: 'Rust',
  python: 'Python',
  java: 'Java',
  dotnet: '.NET',
  cpp: 'C/C++',
  php: 'PHP',
  ruby: 'Ruby',
  web: '网页',
  docs: '文档',
}

export const SKIPPED: Record<SkipReason, string> = {
  dependencies: '依赖目录',
  buildOutput: '构建产物',
  hidden: '隐藏目录',
  link: '目录联接或链接',
  submodule: '子模块',
}

export const MISSING: Record<MissingKind, string> = {
  project: '项目',
  worktree: '工作树',
  material: '资料',
}
