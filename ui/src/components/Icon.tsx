const PATHS = {
  arrow: 'm9 6 6 6-6 6',
  back: 'M19 12H5m6-6-6 6 6 6',
  bookmark: 'M6 21V4a1 1 0 0 1 1-1h10a1 1 0 0 1 1 1v17l-6-4-6 4Z',
  check: 'm5 12 4 4L19 6',
  close: 'm6 6 12 12M18 6 6 18',
  code: 'm8 7-5 5 5 5m8-10 5 5-5 5',
  compare:
    'M6 15V6m0 0L3 9m3-3 3 3m9 0v9m0 0-3-3m3 3 3-3M3 18a3 3 0 1 0 6 0 3 3 0 0 0-6 0ZM15 6a3 3 0 1 0 6 0 3 3 0 0 0-6 0Z',
  copy: 'M9 9h11v11H9ZM5 15H4V4h11v1',
  edit: 'M4 20h4L19 9l-4-4L4 16v4Zm9-13 4 4',
  file: 'M6 3h8l5 5v13H5V3h1Zm7 0v6h6M9 13h6m-6 4h4',
  folder: 'M3 6a2 2 0 0 1 2-2h5l2 3h7a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2Zm0 4h18',
  git: 'M6 3v12m12-6c0 6-4 6-8 6M9 18a3 3 0 1 1-6 0 3 3 0 0 1 6 0Zm12-12a3 3 0 1 1-6 0 3 3 0 0 1 6 0Z',
  here: 'M3 12h5m8 0h5M8 12a4 4 0 1 0 8 0 4 4 0 1 0-8 0Z',
  link: 'M14 4h6v6m0-6-9 9M18 14v5a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1h5',
  pin: 'M12 16v5M8 3h8l-1 6 3 4v3H6v-3l3-4-1-6Z',
  play: 'M8 5v14l11-7L8 5Z',
  plus: 'M12 5v14M5 12h14',
  refresh: 'M20 11a8 8 0 0 0-14.3-4L4 9m0-5v5h5M4 13a8 8 0 0 0 14.3 4l1.7-2m0 5v-5h-5',
  search: 'm20 20-4.8-4.8M10.5 17a6.5 6.5 0 1 1 0-13 6.5 6.5 0 0 1 0 13Z',
  settings:
    'M4 7h9m4 0h3M4 17h3m4 0h9M13 7a2 2 0 1 0 4 0 2 2 0 0 0-4 0ZM7 17a2 2 0 1 0 4 0 2 2 0 0 0-4 0Z',
  stack: 'm3 8 9-5 9 5-9 5-9-5Zm0 5 9 5 9-5m-18 4 9 5 9-5',
  stop: 'M7 7h10v10H7Z',
  swap: 'M7 7h13l-3-3m0 13H4l3 3',
  terminal: 'M4 5h16v14H4Zm3 4 3 3-3 3m6 0h4',
  trash: 'M5 7h14M10 7V4h4v3m-7 0 1 13h8l1-13m-7 4v5m4-5v5',
  warning: 'M12 4 2.8 20h18.4L12 4Zm0 6v4m0 3v.01',
} as const

export type IconName = keyof typeof PATHS

/** 图标只作装饰，含义由旁边的文字或按钮名称给出。 */
export function Icon({ name }: { name: IconName }) {
  return (
    <svg
      viewBox="0 0 24 24"
      aria-hidden="true"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.8"
      strokeLinecap="round"
      strokeLinejoin="round"
    >
      <path d={PATHS[name]} />
    </svg>
  )
}

export function Logo() {
  return (
    <svg className="logo" viewBox="0 0 28 28" aria-hidden="true">
      <rect width="28" height="28" rx="8" />
      <path d="m6 10 8-4 8 4-8 4zM6 14l8 4 8-4M6 18l8 4 8-4" />
    </svg>
  )
}
