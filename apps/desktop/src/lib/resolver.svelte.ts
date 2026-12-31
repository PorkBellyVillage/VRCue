import { api } from './api'
import { toast, ui } from './state.svelte'
import { t, type MessageKey } from '../i18n/index.svelte'
import type { ConnectionReport, ResolverAudit, ResolverState } from './types'

export const stateLabels: Record<ResolverState, MessageKey> = {
  active: 'bridge.active',
  disconnected: 'bridge.disconnected',
  legacy: 'bridge.legacy',
  original: 'bridge.original',
  repair: 'bridge.repair',
  missing: 'bridge.missing',
  unknown: 'bridge.unknown',
}

export const resolver = $state({
  info: null as ResolverAudit | null,
  report: null as ConnectionReport | null,
  failed: false,
  working: false,
  routing: false,
  via: undefined as string | null | undefined,
})
let checking: Promise<void> | null = null
let refreshPending = false
let routeRequest = 0

// PAC discovery may be slow. It must never hold up a restore or bridge repair.
async function inspectRoute() {
  const prefs = ui.summary?.prefs
  if (!prefs) return
  const id = ++routeRequest
  resolver.routing = true
  const result = await api.route(prefs).catch(() => undefined)
  if (id !== routeRequest) return
  resolver.via = result?.via
  resolver.routing = false
}

export function inspectResolver(): Promise<void> {
  if (checking) {
    // A bridge upgrade can finish while the original is being verified.
    // Coalesce all later requests into one fresh observation.
    refreshPending = true
    return checking
  }
  if (resolver.working) return Promise.resolve()
  const previous = resolver.info
  resolver.working = true
  void inspectRoute()
  checking = api
    .connectionReport()
    .then((report) => {
      resolver.report = report
      resolver.failed = false
      const info = report.audit
      resolver.info = info
      if (info.state === 'disconnected' && previous?.state === 'active') {
        toast(t('bridge.connectionHint'), true)
      } else if (previous?.state === 'active' && previous.verified && info.state !== 'active') {
        toast(t('bridge.changed'), true)
      }
    })
    .catch(async () => {
      resolver.failed = true
      // The settings page can still offer Restore if the network report fails.
      resolver.info = await api.bridgeStatus().catch(() => null)
    })
    .finally(() => {
      resolver.working = false
      checking = null
      if (refreshPending) {
        refreshPending = false
        return inspectResolver()
      }
    })
  return checking
}

export async function changeResolver(enable: boolean | 'update', auto = false, network = false) {
  if (checking) await checking
  if (resolver.working) return false
  resolver.working = true
  try {
    if (enable === 'update') {
      resolver.info = await api.beginResolverUpdate()
      toast(t('diagnosis.updateStarted'))
      return true
    }
    resolver.info = await api.bridgeChange(enable, auto, network)
    if (resolver.info.state === 'disconnected') toast(t('bridge.connectionHint'), true)
    else toast(enable ? t('diagnosis.done') : t('bridge.restored'))
    return true
  } catch (error) {
    resolverError(error)
    return false
  } finally {
    resolver.working = false
    await inspectResolver()
  }
}

export function resolverError(error: unknown) {
  const code = String(error)
  const errors: Record<string, MessageKey> = {
    busy: 'bridge.busy',
    readOnly: 'diagnosis.readOnly',
    replace: 'diagnosis.inUse',
    changed: 'bridge.changed',
    unsafePath: 'diagnosis.path',
    missing: 'bridge.firstRun',
    package: 'bridge.package',
    unverified: 'bridge.unverified',
    hosts: 'diagnosis.hostError',
    hostsConflict: 'diagnosis.conflict',
    declined: 'diagnosis.declined',
    proxy: 'diagnosis.proxyError',
    cleanup: 'diagnosis.cleanup',
  }
  toast(t(errors[code] ?? 'bridge.error'), true)
}
