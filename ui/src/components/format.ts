//! 时间、数量和编号的写法。

const clock = new Intl.DateTimeFormat('zh-CN', {
  hour: '2-digit',
  minute: '2-digit',
  hour12: false,
})
const thisYear = new Intl.DateTimeFormat('zh-CN', { month: 'long', day: 'numeric' })
const anyYear = new Intl.DateTimeFormat('zh-CN', { dateStyle: 'long' })
const exact = new Intl.DateTimeFormat('zh-CN', { dateStyle: 'medium', timeStyle: 'medium' })

const MINUTE = 60_000
const DAY = 24 * 60 * MINUTE

/** 相对现在的说法，越久远越简略。 */
export function ago(ms: number, now = Date.now()): string {
  const minutes = Math.floor((now - ms) / MINUTE)
  // 系统时间往回调过之后，之前记下的时间会在将来。只差一点时不必细说，差得多就照实写出。
  if (Math.abs(minutes) < 60) return minutes < 1 ? '刚刚' : `${minutes} 分钟前`
  // 有夏令时的日子不是整 24 小时，所以取整。
  const days = Math.round((midnight(now) - midnight(ms)) / DAY)
  if (days === 0) return `今天 ${clock.format(ms)}`
  if (days === 1) return `昨天 ${clock.format(ms)}`
  const recent = new Date(ms).getFullYear() === new Date(now).getFullYear()
  return (recent ? thisYear : anyYear).format(ms)
}

function midnight(ms: number): number {
  return new Date(ms).setHours(0, 0, 0, 0)
}

export function exactTime(ms: number): string {
  return exact.format(ms)
}

export function count(value: number): string {
  return value.toLocaleString('zh-CN')
}

/** 经过的时间，只保留两级单位。 */
export function duration(ms: number): string {
  const seconds = ms / 1000
  if (seconds < 10) return `${seconds.toFixed(1)} 秒`
  const [hours, minutes] = [Math.floor(seconds / 3600), Math.floor((seconds % 3600) / 60)]
  if (hours > 0) return `${hours} 小时 ${minutes} 分`
  return minutes > 0 ? `${minutes} 分 ${Math.floor(seconds % 60)} 秒` : `${Math.floor(seconds)} 秒`
}

export function fileSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`
  return `${(bytes / 1024 / 1024).toFixed(1)} MB`
}

/** 还没有查到提交信息时使用的短号。查到以后用 Git 给出的唯一缩写。 */
export function shortOid(oid: string): string {
  return oid.slice(0, 7)
}

/** 路径的最后一段。 */
export function baseName(path: string): string {
  return path.split(/[\\/]/).findLast(part => part !== '') ?? path
}
