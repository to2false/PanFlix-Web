export interface Channel {
  id: string
  name: string
  enabled: boolean
}
export interface Settings {
  has_tmdb: boolean
  has_cookie: boolean
  has_proxy: boolean
  interval_minutes: number
  telegram: boolean
  channels: Channel[]
  directory: string
  filter: string
  template: string
}
export interface Show {
  id: number
  name: string
  original_name: string
  overview: string
  poster_path: string | null
  first_air_date: string | null
}
export interface SeasonInfo {
  season_number: number
  name: string
  episode_count: number
}
export interface Episode {
  number: number
  name: string
  air_date: string | null
}
export interface Season {
  episodes: Episode[]
  ended: boolean
}
export interface Progress {
  scanned_at: string | null
  recent: number[]
  season: Season
  latest: number | null
  next: string | null
  files: Record<number, { name: string; source: string | null; size?: number }>
  missing: number[]
  complete: boolean
}
export interface CheckWindow {
  days: number[]
  start: string
  end: string
  interval_minutes: number
  retry_minutes: number | null
}
export interface Subscription {
  window: CheckWindow | null
  tmdb_id: number
  title: string
  poster: string | null
  season: number
  keyword: string
  directory: string | null
  start: number
  interval_minutes: number | null
  enabled: boolean
  use_defaults: boolean
  filter: string
  template: string
}
interface Summary {
  status: string
  started: string
  trigger: string
  elapsed_ms: number
}
export interface Entry extends Subscription {
  plan: { next_check: string; state: string } | null
  id: number
  progress: (Pick<Progress, 'latest' | 'next' | 'complete'> & { latest_saved: number | null; saved: number; missing: number }) | null
  last: Summary | null
}
interface Match {
  episode: number
  share_url: string
  file: string
  target: string
  channel: string
  title: string
  path: string
  result: string
}
export interface EpisodeProgress {
  searched: number | null
  progress: Progress
  matches: Match[]
  stale: boolean
}
export interface Task extends Summary {
  title: string
  progress: Progress | null
  before: number[]
  searched: number | null
  matches: Match[]
  warnings: string[]
}
export interface Resource {
  title: string
  description: string
  channel: string
  drive_type: string
  published_at: string
  share_url: string
  share_code: string
}
export interface DriveFile {
  size?: number
  fid: string
  file_name: string
  path: string
  dir: boolean
}

export async function api<T>(path: string, method = 'GET', body?: unknown): Promise<T> {
  const res = await fetch('/api/' + path, {
    method,
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (!res.ok) throw new Error((await res.text()) || '请求失败，请检查服务')
  return res.status === 204 ? (undefined as T) : res.json()
}
export const numbers = (ns: (string | number)[]) => ns.map((n) => 'E' + n).join('、') || '无'
export const date = (s: string) => new Date(s).toLocaleString('zh-CN', { hour12: false, timeZone: 'Asia/Shanghai' })
export const title = (s: Subscription) => s.title + ' · 第 ' + s.season + ' 季'
export const posterUrl = (path: string) => 'https://image.tmdb.org/t/p/w500' + path
