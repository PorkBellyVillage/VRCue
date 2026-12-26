import type { Language, Preference } from '../i18n/index.svelte'
export const pages = ['overview', 'cache', 'sources', 'logs', 'diagnostics', 'settings'] as const
export type View = (typeof pages)[number]
export type Tone = 'system' | 'light' | 'dark'
export type DownloadLimits = { jobs: number; threads: number }
export type Group = { key: string; name: string; policy: number; download: DownloadLimits | null }
export type Breakdown = [number, number, number, number]
export type Domain = {
  info: { host: string; group: string; first: number; last: number; seen: number; policy: number | null }
  counts: Breakdown
  bytes: Breakdown
  recent: boolean
}
export type Sources = { groups: Group[]; domains: Domain[]; canUndo: boolean }
export type GroupChange = {
  action: 'move' | 'policy' | 'download' | 'create' | 'rename' | 'undo' | 'domainPolicy' | 'delete'
  key?: string
  name?: string
  hosts?: string[]
  policy?: number | null
  download?: DownloadLimits | null
}
export type ResolverState =
  'active' | 'disconnected' | 'legacy' | 'original' | 'repair' | 'missing' | 'unknown'
export type ConnectionReport = {
  audit: ResolverAudit
  originalVersion: string | null
  updating: boolean
  sawGame: boolean
  blocker: 'game' | 'legacy' | 'unavailable' | null
  auto: boolean
  network: boolean
  cleanup: boolean
  hosts: 'local' | 'missing' | 'conflict' | 'dns' | 'unavailable'
  direct: boolean
  aliasDirect: boolean
  scripted: boolean
  managed: boolean
  needsApproval: boolean
  otherInstall: boolean
}
export type ResolverAudit = {
  state: ResolverState
  verified: boolean
  readOnly: boolean
  version: string | null
}
export type Preferences = {
  language: Preference
  theme: Tone
  accent: boolean
  reduced: boolean
  cacheDir: string
  quotaGb: number
  cleanup: boolean
  startup: boolean
  checkUpdates: boolean
  tray: boolean
  jobs: number
  threads: number
  limit: number
  preload: boolean
  proxy: 'system' | 'manual' | 'direct'
  protocol: 'http' | 'socks5'
  host: string
  port: number
  mediaPort: number
  watch: boolean
  youtubePlayback: boolean
  logDays: number
}
export const updateIssues = [
  'network',
  'limited',
  'unavailable',
  'package',
  'integrity',
  'disk',
  'playback',
  'busy',
  'unpackaged',
] as const
export type UpdateStatus = {
  phase: 'idle' | 'checking' | 'downloading' | 'preparing' | 'restarting'
  package: { version: string; notes: string; size: number } | null
  prompt: boolean
  downloaded: number
  issue: (typeof updateIssues)[number] | null
}
export type Snapshot = {
  update: UpdateStatus
  welcome: boolean
  systemLanguage: Language
  bridgeStamp: string
  maintenance: string
  webSignedIn: boolean
  alertStamp: string
  prefs: Preferences
  root: string
  cache: string
  port: number
  version: string
  uptime: number
  revision: number
  observed: boolean
  paused: boolean
  loggedIn: boolean
  loginRefreshed: number
  loginNeedsVerification: boolean
  loginWeb?: boolean
  loginExtension?: boolean
  resolver: boolean
  deno: boolean
  counts: Breakdown
  bytes: Breakdown
  active: number
  failed: number
  requests: number
  hits: number
  players: number
  vrchat: number
  downloaded: number
  delivered: number
  pending: number
  groups: Group[]
  rates: [number, number, number][]
}
export type MediaStatus = 'queued' | 'resolving' | 'downloading' | 'paused' | 'complete' | 'failed'
export type Media = {
  id: string
  title: string
  host: string
  source: string
  group: string
  policy: number
  created: number
  played: number
  expires: number | null
  size: number
  saved: number
  status: MediaStatus
  error: string
  relative: string
  base: string
  bucket: number
  active: boolean
  private: boolean
  auto: boolean
  parallel: boolean
  playbackRevision?: number
  busy: boolean
  ext: string
}
export type Library = { total: number; items: Media[] }
export type LibraryQuery = {
  group?: string
  filter?: string
  offset?: number
  q?: string
  taskList?: boolean
  order?: string
}
export type LogEntry = {
  id: string
  ts: number
  level: 'INFO' | 'WARN' | 'ERROR'
  area: string
  message: string
}
export type LogFilter = {
  q?: string
  level?: string
  area?: string
  offset?: number
  ids?: string[]
  since?: number
  before?: number
}
export type LogPage = { rows: LogEntry[]; total: number; retained: number; failures: number }
export type Choice = { value: string; label: string; hint?: string }
export type Codec = 'vp9' | 'av1' | 'hevc' | 'ac3' | 'mpeg2' | 'vorbis' | 'h264' | 'aac'
export type CodecAction = 'check' | 'install' | 'cancel' | 'enable' | 'disable'
export type CodecItem = {
  codec: Codec
  free: boolean
  status:
    | 'checking'
    | 'ready'
    | 'missing'
    | 'unknown'
    | 'queued'
    | 'installing'
    | 'cancelled'
    | 'noWinget'
    | 'failed'
    | 'timeout'
    | 'unverified'
}
export type CodecReport = {
  automatic: boolean
  running: boolean
  cancelling: boolean
  items: CodecItem[]
}
