import { t, type MessageKey } from '../i18n/index.svelte'
import { api } from './api'
import { assess, codecNames, type Issue } from './diagnostics'
import { inspectResolver, resolver } from './resolver.svelte'
import { ui } from './state.svelte'
import type { Codec, CodecAction, CodecReport } from './types'

export const decoders = $state({
  report: null as CodecReport | null,
  pending: false,
  error: undefined as MessageKey | undefined,
})
let reading = false
let request = 0
let recheckOnReturn = false

export async function updateCodecs(action?: CodecAction) {
  if (decoders.pending || (!action && reading)) return
  if (action === 'check' && decoders.report?.running && decoders.error !== 'codecs.readFailed') return
  const id = ++request
  reading = true
  if (action) decoders.pending = true
  try {
    const report = await (action ? api.codecAction(action) : api.codecStatus())
    if (id !== request) return
    decoders.report = report
    if (action || decoders.error === 'codecs.readFailed') decoders.error = undefined
  } catch {
    if (id !== request) return
    if (!action || action === 'check') {
      decoders.error = 'codecs.readFailed'
      decoders.report = null
    } else decoders.error = 'codecs.actionFailed'
  } finally {
    if (id === request) {
      reading = false
      decoders.pending = false
    }
  }
}

export async function codecHelp(codec: Codec) {
  if (decoders.error === 'codecs.openFailed') decoders.error = undefined
  recheckOnReturn = true
  try {
    await api.codecHelp(codec)
  } catch {
    recheckOnReturn = false
    decoders.error = 'codecs.openFailed'
  }
}

const assessment = $derived.by(() => {
  const s = ui.summary
  const pending =
    !s ||
    !!ui.fault ||
    s.maintenance === 'checking' ||
    resolver.working ||
    resolver.routing ||
    (!resolver.report && !resolver.failed) ||
    decoders.pending ||
    (!decoders.report && !decoders.error)
  return assess(
    resolver.failed ? null : resolver.report,
    s?.port ?? 0,
    resolver.via,
    decoders.report,
    pending,
  )
})

export const health = {
  get result() {
    return assessment
  },
  get checking() {
    return assessment.level === 'checking'
  },
  get summary() {
    const { level, required, optional } = assessment
    if (level === 'checking') return t('health.checking')
    if (level === 'ready') return t('health.passed')
    if (level === 'limited') return t('health.limitedTitle')
    return (
      t('health.required', { count: required.length }) +
      (optional.length ? t('health.extra', { count: optional.length }) : '')
    )
  },
}

export function issueTitle(issue: Issue) {
  return t(issue.title, { name: issue.codec ? codecNames[issue.codec] : '' })
}

export function recheck() {
  void inspectResolver()
  void updateCodecs('check')
}

// Observe the native startup job even when Diagnostics has never been opened.
// Only explicit user checks and returning from decoder help request a new
// read-only scan. Installation remains entirely under the existing controls.
export function monitorDiagnostics() {
  let lastCheck = Date.now()
  let polling = false
  let ticks = 0
  const resume = () => {
    if (document.hidden || !ui.summary) return
    if (recheckOnReturn && document.hasFocus()) {
      recheckOnReturn = false
      void updateCodecs('check')
    } else void updateCodecs()
    if (Date.now() - lastCheck > 2000 && !resolver.working) {
      lastCheck = Date.now()
      void inspectResolver()
    }
  }
  const timer = setInterval(async () => {
    if (document.hidden || !ui.summary) return
    if (decoders.report?.running || (!decoders.report && !decoders.error)) void updateCodecs()
    if (++ticks % 4 || polling || resolver.working) return
    polling = true
    const previous = resolver.report
    const blocker = await api.bridgeBlocker().catch(() => 'unavailable' as const)
    polling = false
    if (resolver.working || previous !== resolver.report) return
    if (
      (previous && !resolver.failed && blocker !== previous.blocker) ||
      Date.now() - lastCheck > 60000
    ) {
      lastCheck = Date.now()
      void inspectResolver()
      void updateCodecs()
    }
  }, 500)
  window.addEventListener('focus', resume)
  document.addEventListener('visibilitychange', resume)
  return () => {
    clearInterval(timer)
    window.removeEventListener('focus', resume)
    document.removeEventListener('visibilitychange', resume)
  }
}
