import type { MessageKey } from '../i18n/index.svelte'
import type { Codec, CodecReport, ConnectionReport } from './types'

export const codecNames: Record<Codec, string> = {
  vp9: 'VP9',
  av1: 'AV1',
  hevc: 'H.265 / HEVC',
  ac3: 'AC-3 / Dolby Digital',
  mpeg2: 'MPEG-2',
  vorbis: 'Ogg Vorbis',
  h264: 'H.264 / AVC',
  aac: 'AAC',
}
export const requiredCodec = (codec: Codec) => codec === 'h264' || codec === 'aac'

type Check = 'resolve' | 'backup' | 'game' | 'play' | 'alias' | 'upstream'
export type Issue = {
  id: string
  title: MessageKey
  hint: MessageKey
  action: 'check' | 'connect' | 'network' | 'proxy' | 'port' | 'help' | 'codecs'
  codec?: Codec
}

// This assessment describes the UI only. No routing, maintenance or download
// decision depends on it. Each row and the global badge use the same result.
export function assess(
  r: ConnectionReport | null,
  port: number,
  via: string | null | undefined,
  codecs: CodecReport | null,
  pending: boolean,
) {
  const rows: Partial<Record<Check, Issue>> = {}
  const required: Issue[] = []
  const optional: Issue[] = []
  function fail(key: Check, title: MessageKey, hint: MessageKey, action: Issue['action'] = 'check') {
    const issue = { id: key + '.' + title, title, hint, action }
    rows[key] = issue
    required.push(issue)
  }
  if (r) {
    const { state, verified, readOnly } = r.audit
    if (r.updating)
      fail(
        'resolve',
        'diagnosis.updating',
        r.sawGame || r.blocker === 'game' ? 'diagnosis.updateRunning' : 'diagnosis.updateWait',
        'connect',
      )
    else if (state === 'missing') fail('resolve', 'bridge.missing', 'bridge.firstRun')
    else if (r.otherInstall) fail('resolve', 'health.other', 'diagnosis.otherInstall', 'connect')
    else if (r.needsApproval) fail('resolve', 'diagnosis.reviewAuto', 'diagnosis.approval', 'connect')
    else if (state === 'disconnected') fail('resolve', 'bridge.disconnected', 'bridge.connectionHint')
    else if (state === 'unknown') fail('resolve', 'bridge.unknown', 'bridge.unverified')
    else if (state === 'original') fail('resolve', 'bridge.original', 'health.connect', 'connect')
    else if (state === 'legacy')
      fail(
        'resolve',
        'bridge.legacy',
        verified ? 'bridge.migrate' : 'bridge.unverified',
        verified ? 'connect' : 'check',
      )
    else if (state === 'repair') fail('resolve', 'bridge.repair', 'health.connect', 'connect')
    else if (state !== 'active' || !readOnly)
      fail('resolve', 'health.unprotected', 'health.protect', 'connect')
    if (!verified)
      fail('backup', 'health.signature', state === 'missing' ? 'bridge.firstRun' : 'bridge.unverified')

    // A running game prevents file replacement. It is normal during playback.
    if (r.blocker === 'legacy') fail('game', 'health.legacy', 'bridge.legacyRunning')
    else if (r.blocker !== null && r.blocker !== 'game')
      fail('game', 'diagnosis.game', 'bridge.checkFailed')
    else if (
      r.blocker === 'game' &&
      verified &&
      !r.updating &&
      (['original', 'legacy', 'repair'].includes(state) || (state === 'active' && !readOnly))
    )
      fail(
        'game',
        'health.waitGame',
        r.auto && !r.needsApproval && state === 'original' ? 'diagnosis.pending' : 'bridge.gameRunning',
      )
    if (!port) fail('play', 'service.down', 'health.port', 'port')
    else if (!r.direct) fail('play', 'health.local', 'health.localHint')
    if (r.hosts !== 'local') {
      const reason = r.hosts
      fail(
        'alias',
        `diagnosis.${reason}`,
        reason === 'missing' ? 'health.mapping' : reason === 'dns' ? 'health.dns' : 'health.conflict',
        reason === 'missing' ? 'network' : 'check',
      )
    } else if (r.scripted) fail('alias', 'diagnosis.script', 'health.script')
    else if (!r.aliasDirect) fail('alias', 'diagnosis.needProxy', 'health.exception', 'network')
    if (via === undefined) fail('upstream', 'health.route', 'health.proxy', 'proxy')
  } else {
    required.push({ id: 'report', title: 'health.report', hint: 'health.retry', action: 'check' })
  }
  if (!codecs) {
    required.push({ id: 'codecs', title: 'codecs.title', hint: 'codecs.readFailed', action: 'codecs' })
  } else {
    for (const codec of Object.keys(codecNames) as Codec[]) {
      const status = codecs.items.find((item) => item.codec === codec)?.status
      if (status === 'ready') continue
      if (codecs.running && (status === 'checking' || status === 'queued' || status === 'installing'))
        continue
      const unknown =
        !status || ['checking', 'unknown', 'cancelled', 'queued', 'installing'].includes(status)
      const list = requiredCodec(codec) ? required : optional
      list.push({
        id: codec + (unknown ? '.unknown' : '.missing'),
        codec,
        title: unknown ? 'health.unconfirmed' : 'health.missing',
        hint: unknown
          ? 'health.retryCodec'
          : codec === 'h264'
            ? 'health.h264'
            : codec === 'aac'
              ? 'health.aac'
              : codec === 'ac3' || codec === 'hevc'
                ? 'health.oem'
                : 'health.format',
        action: unknown ? 'codecs' : 'help',
      })
    }
  }
  const issues = [...required, ...optional]
  // A queued optional extension must not hide a known required failure.
  const probing = codecs?.running && codecs.items.some((item) => item.status === 'checking')
  const level =
    pending || probing
      ? 'checking'
      : required.length
        ? 'repair'
        : codecs?.running
          ? 'checking'
          : optional.length
            ? 'limited'
            : 'ready'
  return { rows, required, optional, issues, level }
}
