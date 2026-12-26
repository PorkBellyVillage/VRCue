<script lang="ts">
  import { onMount } from 'svelte'
  import {
    Cable,
    Download,
    FolderCheck,
    Gamepad2,
    HardDrive,
    RefreshCw,
    ShieldCheck,
    Globe,
    Check,
    CircleAlert,
  } from '@lucide/svelte'
  import { t, type MessageKey } from '../../i18n/index.svelte'
  import { api } from '../../lib/api'
  import { resolver, changeResolver, stateLabels } from '../../lib/resolver.svelte'
  import { confirm, ui } from '../../lib/state.svelte'
  import Toggle from '../../components/Toggle.svelte'
  import CodecDiagnostics from './CodecDiagnostics.svelte'
  import type { ConnectionReport, Snapshot } from '../../lib/types'
  let { s }: { s: Snapshot } = $props()
  let info = $state<ConnectionReport | null>(null)
  let codecs: CodecDiagnostics
  let checking = $state(false),
    saving = $state(false),
    error = $state(false)
  let auto = $state(true),
    network = $state(true),
    via = $state<string | null | undefined>()
  const connect = $derived(ui.filter === 'connect')
  const busy = $derived(saving || checking)
  const maintenanceLabel = $derived.by((): MessageKey => {
    if (!info) return 'diagnosis.wait'
    if (info.updating) return 'diagnosis.updating'
    if (changed) return 'diagnosis.unsaved'
    if (s.maintenance === 'checking') return 'diagnosis.checkAuto'
    if (s.maintenance === 'waiting' && info.blocker && info.audit.state !== 'active')
      return 'diagnosis.waitAuto'
    if (info.needsApproval || (info.auto && (!info.audit.verified || info.audit.state === 'repair')))
      return 'diagnosis.reviewAuto'
    return info.auto ? 'diagnosis.autoOn' : 'diagnosis.disabled'
  })
  const current = $derived(info?.audit.state)
  const enabled = $derived(current === 'active')
  const changed = $derived(info && (info.auto !== auto || info.network !== network))
  const canRestore = $derived(
    info &&
      (info.cleanup ||
        info.updating ||
        (info.audit.state === 'original' && (info.auto || info.network)) ||
        ['active', 'legacy', 'repair', 'disconnected'].includes(info.audit.state)),
  )
  const canConnect = $derived(
    !!info?.audit.verified &&
      !info.blocker &&
      (!network || !['conflict', 'unavailable'].includes(info.hosts)),
  )
  const status = $derived.by(() => {
    if (!info) return []
    const r = info
    const alias =
      r.hosts !== 'local'
        ? t(`diagnosis.${r.hosts}`)
        : r.scripted
          ? t('diagnosis.script')
          : r.aliasDirect
            ? t('diagnosis.local')
            : t('diagnosis.needProxy')
    return [
      {
        icon: Cable,
        title: t('diagnosis.resolve'),
        value: enabled && r.audit.readOnly ? t('diagnosis.protected') : t(stateLabels[r.audit.state]),
        ok: enabled ? r.audit.readOnly : r.updating && r.audit.state === 'original' && !r.audit.readOnly,
      },
      {
        icon: ShieldCheck,
        title: t('diagnosis.backup'),
        value: [r.originalVersion, t(r.audit.verified ? 'diagnosis.verified' : 'diagnosis.failed')]
          .filter(Boolean)
          .join(' · '),
        ok: r.audit.verified,
      },
      {
        icon: Gamepad2,
        title: t('diagnosis.game'),
        value: t(
          r.blocker === 'game'
            ? 'diagnosis.running'
            : r.blocker === 'legacy'
              ? 'bridge.legacy'
              : r.blocker
                ? 'diagnosis.failed'
                : 'diagnosis.idle',
        ),
        ok: !r.blocker,
      },
      {
        icon: HardDrive,
        title: t('diagnosis.play'),
        value:
          s.port && r.direct
            ? '127.0.0.1:' + s.port + ' · ' + t('diagnosis.local')
            : t(s.port ? 'diagnosis.localPolicy' : 'service.down'),
        ok: !!s.port && r.direct,
      },
      {
        icon: Globe,
        title: t('diagnosis.alias'),
        value: alias,
        ok: r.hosts === 'local' && r.aliasDirect,
      },
      {
        icon: Download,
        title: t('diagnosis.upstream'),
        value:
          via === undefined
            ? t('diagnosis.failed')
            : (s.prefs.proxy === 'system' ? t('proxy.system') + ' · ' : '') + (via ?? t('proxy.direct')),
        ok: via !== undefined,
      },
    ]
  })
  const label = $derived<MessageKey>(
    info?.updating
      ? 'diagnosis.finishUpdate'
      : current === 'original' || current === 'legacy'
        ? 'bridge.install'
        : current === 'repair'
          ? 'bridge.update'
          : !enabled || info?.needsApproval
            ? 'diagnosis.repair'
            : 'diagnosis.apply',
  )
  // A draft never grants permission to replace a resolver or add a hosts entry.
  const draftKey = 'vrcue.connection.draft'
  let edited = $state(false)
  function draft() {
    try {
      const value = JSON.parse(localStorage.getItem(draftKey) ?? 'null')
      if (typeof value?.auto === 'boolean' && typeof value.network === 'boolean') return value
    } catch {
      /* Optional local draft. */
    }
    return null
  }
  function remember(keep: boolean) {
    try {
      if (keep) localStorage.setItem(draftKey, JSON.stringify({ auto, network }))
      else localStorage.removeItem(draftKey)
    } catch {
      /* The active configuration is saved by the native host. */
    }
  }
  function toggle(key: 'auto' | 'network', value: boolean) {
    if (key === 'auto') auto = value
    else network = value
    edited = true
    remember(!!changed)
  }
  function cancel() {
    if (!info || busy) return
    ui.filter = ''
    remember(false)
    edited = false
    auto = info.auto
    network = info.network
  }
  async function check(reset = false) {
    if (checking) return
    checking = true
    error = false
    try {
      const [r, route] = await Promise.all([
        api.connectionReport(),
        api.route($state.snapshot(s.prefs)).catch(() => undefined),
      ])
      if (!info || reset || (!edited && !draft())) {
        auto = r.auto || (!reset && !r.updating && connect && !r.network)
        network = r.network
        const pending = !reset && !r.updating && draft()
        if (pending) {
          auto = pending.auto
          network = pending.network
        }
      }
      info = r
      resolver.info = r.audit
      via = route?.via
    } catch {
      error = true
    } finally {
      checking = false
    }
  }
  onMount(() => {
    void check()
    let previousStamp = s.bridgeStamp
    const timer = setInterval(async () => {
      if (busy || document.hidden || !info) return
      const previous = info
      const blocker = await api.bridgeBlocker().catch(() => 'unavailable' as const)
      if (
        !busy &&
        previous === info &&
        (s.bridgeStamp !== previousStamp ||
          blocker !== info.blocker ||
          resolver.info?.state !== info.audit.state ||
          resolver.info?.readOnly !== info.audit.readOnly)
      ) {
        previousStamp = s.bridgeStamp
        void check()
      }
    }, 2000)
    return () => clearInterval(timer)
  })
  async function submit() {
    if (!canConnect || busy) return
    saving = true
    const ok = await changeResolver(true, auto, network)
    if (ok) {
      ui.filter = ''
      remember(false)
      edited = false
    } else if (changed) remember(true)
    await check(ok)
    saving = false
  }
  function beginUpdate() {
    confirm(t('diagnosis.update'), t('diagnosis.updateHint'), t('diagnosis.startUpdate'), async () => {
      saving = true
      await changeResolver('update')
      await check(true)
      saving = false
    })
  }
  function restore() {
    confirm(t('bridge.restore'), t('bridge.restoreHint'), t('bridge.restore'), async () => {
      saving = true
      if (await changeResolver(false)) {
        ui.filter = ''
        remember(false)
        edited = false
      }
      await check(true)
      saving = false
    })
  }
</script>

<section aria-label={t('diagnosis.title')}>
  <div class="page-head">
    <h1>{t('diagnosis.title')}</h1>
    <div class="tools">
      <strong class:good={maintenanceLabel === 'diagnosis.autoOn'}
        ><FolderCheck />{t(maintenanceLabel)}</strong
      >
      <button
        class="link row"
        disabled={busy}
        onclick={() => {
          void check()
          codecs.recheck()
        }}><RefreshCw class={checking ? 'spin' : ''} />{t('diagnosis.refresh')}</button
      >
    </div>
  </div>
  {#if error}<p role="alert">{t('bridge.checkFailed')}</p>{/if}
  {#if info}
    <div class="columns">
      <div>
        <dl>
          {#each status as row}
            {@const Icon = row.icon}
            <div class="spread">
              <dt><Icon />{row.title}</dt>
              <dd class:good={row.ok} class:warn={!row.ok}>
                {row.value}{#if row.ok}<Check />{:else}<CircleAlert />{/if}
              </dd>
            </div>
          {/each}
        </dl>
        <small>{t('diagnosis.upstreamHint')}</small>
        {#if info.updating && !info.needsApproval && info.audit.verified && current === 'original' && (!info.blocker || info.blocker === 'game')}
          <p role="status">
            {t(
              info.blocker === 'game' || info.sawGame
                ? 'diagnosis.updateRunning'
                : 'diagnosis.updateWait',
            )}
          </p>
        {:else if info.blocker}
          <p class="warn">
            {t(
              info.blocker === 'game' &&
                (current === 'original' || current === 'missing') &&
                info.auto &&
                !info.needsApproval
                ? 'diagnosis.pending'
                : info.blocker === 'game'
                  ? 'bridge.gameRunning'
                  : info.blocker === 'legacy'
                    ? 'bridge.legacyRunning'
                    : 'bridge.checkFailed',
            )}
          </p>
        {:else if info.needsApproval}<p class="warn">{t('diagnosis.approval')}</p>
        {:else if !enabled}<p>
            {t(
              info.audit.verified
                ? 'diagnosis.confirm'
                : current === 'missing'
                  ? 'bridge.firstRun'
                  : 'bridge.unverified',
            )}
          </p>{/if}
        {#if info.otherInstall}<p class="warn">{t('diagnosis.otherInstall')}</p>{/if}
      </div>
      <div class="controls">
        {#if !info.updating}
          {#if changed}<small>{t('diagnosis.draft')}</small>{/if}
          <div class="option spread">
            <div>
              {t('diagnosis.auto')}
              <small>{t('diagnosis.autoHint')}</small>
              <small class:caution={!auto}>{t('diagnosis.autoOff')}</small>
            </div>
            <Toggle
              label={t('diagnosis.auto')}
              value={auto}
              disabled={busy}
              change={(v) => toggle('auto', v)}
            />
          </div>
          <div class="option spread">
            <div>
              {t('diagnosis.network')}
              <small
                >{t('diagnosis.networkHint')}
                {t(
                  info.hosts === 'missing'
                    ? 'diagnosis.uac'
                    : info.managed
                      ? 'diagnosis.owned'
                      : info.hosts === 'conflict' || info.hosts === 'unavailable'
                        ? 'diagnosis.hostError'
                        : 'diagnosis.existing',
                )}</small
              >
              {#if network}<small>{t('diagnosis.scope')}</small>{:else if info.cleanup}<small
                  >{t('diagnosis.remove')}</small
                >{/if}
              <small class:caution={!network}>{t('diagnosis.networkOff')}</small>
            </div>
            <Toggle
              label={t('diagnosis.network')}
              value={network}
              disabled={busy}
              change={(v) => toggle('network', v)}
            />
          </div>
        {/if}
        <div class="modal-actions">
          {#if canRestore}<button
              class="link restore"
              disabled={busy || !!info.blocker}
              onclick={restore}>{t('bridge.restore')}</button
            >{/if}
          {#if !info.updating && (enabled || current === 'disconnected') && info.audit.verified}
            <button
              class="link"
              disabled={busy || !!info.blocker || !!changed || error}
              onclick={beginUpdate}>{t('diagnosis.update')}</button
            >
          {/if}
          {#if changed}<button class="soft" disabled={busy} onclick={cancel}>{t('common.cancel')}</button
            >{/if}
          <button class="primary" disabled={!canConnect || busy || error} onclick={() => submit()}
            >{t(saving ? 'bridge.checking' : label)}</button
          >
        </div>
      </div>
    </div>
  {/if}
  <CodecDiagnostics bind:this={codecs} />
</section>

<style>
  .columns {
    display: grid;
    grid-template-columns: minmax(0, 1.05fr) minmax(0, 1fr);
    gap: clamp(22px, 3vw, 52px);
    border-top: 1px solid var(--line);
    padding-block: 24px;
  }
  @media (max-width: 980px) {
    .columns {
      grid-template-columns: 1fr;
    }
  }
  .controls {
    padding: 4px 0;
  }
  .tools {
    font-size: 13px;
  }
  .tools strong,
  dt,
  dd {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .tools :global(svg),
  dl :global(svg) {
    width: 16px;
    height: 16px;
    flex-shrink: 0;
  }
  .tools :global(.spin) {
    animation: spin 1s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
  dl {
    margin: 0;
    border: 1px solid var(--line);
    border-radius: 11px;
    overflow: hidden;
    font-size: 13px;
  }
  dl > div {
    padding: 16px;
    gap: 15px;
  }
  dl > div + div {
    border-top: 1px solid var(--line);
  }
  dt {
    color: var(--sub);
    flex-shrink: 0;
  }
  dd {
    margin: 0;
    justify-content: flex-end;
    overflow-wrap: anywhere;
    text-align: right;
    font-weight: 550;
  }
  .good {
    color: var(--connected);
  }
  .warn {
    color: var(--attention);
  }
  p {
    margin: 12px 0 0;
    padding: 10px 12px;
    border-radius: 8px;
    background: var(--soft);
    font-size: 13px;
    line-height: 1.55;
  }
  small {
    display: block;
    color: var(--sub);
    line-height: 1.55;
    font-size: 12px;
    margin: 4px 0 0;
    font-weight: 400;
  }
  small.caution {
    color: var(--caution);
    font-weight: 700;
  }
  dl + small {
    margin-top: 7px;
  }
  .option {
    padding: 15px 0;
    gap: 24px;
    font-weight: 600;
  }
  .option + .option {
    border-top: 1px solid var(--line);
  }
  .modal-actions {
    border-top: 1px solid var(--line);
    padding-top: 18px;
    margin-top: 5px;
    flex-wrap: wrap;
  }
  .restore {
    margin-right: auto;
  }
</style>
