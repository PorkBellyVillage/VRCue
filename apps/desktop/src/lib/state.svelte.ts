import { pages, type View, type Snapshot, type Media, type Tone } from './types'
import { language, t } from '../i18n/index.svelte'
import { api } from './api'

type Notice = { text: string; error: boolean; warning: boolean; link?: 'exports' | 'logs' | 'alerts' }
// The service replaces snapshots atomically. Avoid creating reactive proxies
// for every sample, group and task in each polling response.
let snapshot = $state.raw<Snapshot | null>(null)
export const ui = $state({
  page: 'overview' as View,
  direction: 1,
  get summary() {
    return snapshot
  },
  fault: '',
  appearance: null as Pick<Snapshot['prefs'], 'theme' | 'accent' | 'reduced'> | null,
  group: '',
  filter: '',
  busy: false,
  add: false,
  alertsOpen: false,
  media: null as Media | null,
  notice: null as Notice | null,
  savedThumb: 0,
  serial: 0,
  dirty: false,
  confirm: null as { heading: string; text: string; accept: string; action: () => Promise<void> } | null,
})

let notification: ReturnType<typeof setTimeout>
let counter = 0
export function toast(text: string, error = false, link?: Notice['link'], warning = false) {
  clearTimeout(notification)
  ui.notice = { text, error, link, warning }
  notification = setTimeout(() => (ui.notice = null), error || link ? 8400 : 3600)
}
export function handle(e: unknown) {
  toast(String(e), true)
}
export async function refresh() {
  const update = ++counter
  try {
    const data = await api.snapshot()
    if (update === counter) {
      language.system = data.systemLanguage
      language.saved = data.prefs.language
      snapshot = data
      ui.fault = ''
    }
  } catch (e) {
    ui.fault = String(e)
  }
}
export async function run(action: () => Promise<unknown>, message = '') {
  try {
    await action()
    ui.serial++
    await refresh()
    if (message) toast(message)
    return true
  } catch (e) {
    handle(e)
    return false
  }
}
export function confirm(heading: string, text: string, accept: string, action: () => Promise<void>) {
  ui.confirm = { heading, text, accept, action }
}
export function scrollToTop() {
  document.querySelector('main')?.scrollTo(0, 0)
}
export function go(page: View, group = '', filter = '') {
  const move = () => {
    ui.dirty = false
    ui.notice = null
    ui.direction = pages.indexOf(page) > pages.indexOf(ui.page) ? 1 : -1
    ui.page = page
    ui.group = group
    ui.filter = filter
    scrollToTop()
  }
  if (ui.dirty && page !== ui.page) {
    confirm(t('settings.discardTitle'), t('settings.discardHint'), t('settings.discard'), async () =>
      move(),
    )
    return
  }
  move()
}
export function tone(value: Tone, dark: boolean) {
  return value === 'system' ? (dark ? 'dark' : 'light') : value
}
export function applyTheme(theme: Tone, accent: boolean, reduced: boolean) {
  const root = document.documentElement
  root.dataset.tone = tone(theme, matchMedia('(prefers-color-scheme: dark)').matches)
  root.dataset.accent = accent ? 'system' : 'brand'
  root.dataset.motion = reduced ? 'reduce' : 'auto'
}
