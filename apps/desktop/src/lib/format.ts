import { t } from '../i18n/index.svelte'
import type { Choice, MediaStatus } from './types'

export const buckets = () => [
  t('bucket.keep'),
  t('bucket.temp'),
  t('bucket.expired'),
  t('bucket.partial'),
]
export const statusLabel = (status: MediaStatus) => t(`status.${status}`)
export function bytes(n: number) {
  if (!n) return '0 B'
  const unit = Math.min(Math.floor(Math.log(n) / Math.log(1000)), 4)
  return Number((n / 1000 ** unit).toFixed(unit ? 1 : 0)) + ' ' + ['B', 'KB', 'MB', 'GB', 'TB'][unit]
}
export function time(ts: number, withMs = false) {
  if (!ts) return '—'
  const d = new Date(ts)
  const pad = (v: number) => String(v).padStart(2, '0')
  const md = pad(d.getMonth() + 1) + '-' + pad(d.getDate())
  return (
    md +
    ' ' +
    pad(d.getHours()) +
    ':' +
    pad(d.getMinutes()) +
    ':' +
    pad(d.getSeconds()) +
    (withMs ? '.' + String(d.getMilliseconds()).padStart(3, '0') : '')
  )
}
export const total = (a: number[]) => a.reduce((x, y) => x + y, 0)
export const percent = (have: number, size: number) =>
  size ? Math.min(100, Math.floor((have / size) * 100)) : 0
export const policy = (value: number) =>
  value === 0
    ? t('policy.keep')
    : value === -1
      ? t('policy.record')
      : value % 24 === 0
        ? t('common.days', { count: value / 24 })
        : t('common.hours', { count: value })
export const rules = (): Choice[] =>
  [0, 1, 6, 12, 24, 72, 168, 336, 720, 2160].map((v) => ({
    label: policy(v),
    value: String(v),
  }))
export const options = (pairs: [string, string][]): Choice[] =>
  pairs.map(([value, label]) => ({ value, label }))
