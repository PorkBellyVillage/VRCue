<script lang="ts">
  import { onMount, untrack } from 'svelte'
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
    CircleCheck,
    LoaderCircle,
    TriangleAlert,
  } from '@lucide/svelte'
  import { t, type MessageKey } from '../../i18n/index.svelte'
  import {
    health,
    issueTitle,
    recheck,
    codecHelp,
    updateCodecs,
    decoders,
  } from '../../lib/diagnostics.svelte'
  import type { Issue } from '../../lib/diagnostics'
  import { resolver, changeResolver, inspectResolver } from '../../lib/resolver.svelte'
  import { confirm, go, toast, ui } from '../../lib/state.svelte'
  import Toggle from '../../components/Toggle.svelte'
  import CodecDiagnostics from './CodecDiagnostics.svelte'
  import type { Snapshot } from '../../lib/types'
  let { s }: { s: Snapshot } = $props()
  const info = $derived(resolver.report)
  const checking = $derived(resolver.working)
  const error = $derived(resolver.failed)
  const via = $derived(resolver.via)
  const result = $derived(health.result)
  let saving = $state(false)
  let auto = $state(true),
    network = $state(true)
  let applyButton = $state<HTMLButtonElement>()
  let networkOption = $state<HTMLDivElement>()
  let guide = $state<HTMLDivElement>()
  const connect = $derived(ui.filter === 'connect')
  const busy = $derived(saving || checking)
  const maintenanceLabel = $derived.by((): MessageKey => {
    if (error) return 'diagnosis.reviewAuto'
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
        value: result.rows.resolve ? issueTitle(result.rows.resolve) : t('diagnosis.protected'),
        ok: !result.rows.resolve,
      },
      {
        icon: ShieldCheck,
        title: t('diagnosis.backup'),
        value: [r.originalVersion, t(r.audit.verified ? 'diagnosis.verified' : 'diagnosis.failed')]
          .filter(Boolean)
          .join(' · '),
        ok: !result.rows.backup,
      },
      {
        icon: Gamepad2,
        title: t('diagnosis.game'),
        value: t(
          r.blocker === 'game'
            ? result.rows.game
              ? 'health.waitGame'
              : enabled
                ? 'health.playing'
                : 'diagnosis.running'
            : r.blocker === 'legacy'
              ? 'bridge.legacy'
              : r.blocker
                ? 'diagnosis.failed'
                : 'diagnosis.idle',
        ),
        ok: !result.rows.game,
      },
      {
        icon: HardDrive,
        title: t('diagnosis.play'),
        value:
          s.port && r.direct
            ? '127.0.0.1:' + s.port + ' · ' + t('diagnosis.local')
            : t(s.port ? 'diagnosis.localPolicy' : 'service.down'),
        ok: !result.rows.play,
      },
      {
        icon: Globe,
        title: t('diagnosis.alias'),
        value: alias,
        ok: !result.rows.alias,
      },
      {
        icon: Download,
        title: t('diagnosis.upstream'),
        value: resolver.routing
          ? t('health.checking')
          : via === undefined
            ? t('diagnosis.failed')
            : (s.prefs.proxy === 'system' ? t('proxy.system') + ' · ' : '') + (via ?? t('proxy.direct')),
        ok: !result.rows.upstream && !resolver.routing,
        waiting: resolver.routing,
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
  function sync(reset = false) {
    if (!info) return
    auto = info.auto || (!reset && !info.updating && connect && !info.network)
    network = info.network
    const pending = !reset && !info.updating && draft()
    if (pending) {
      auto = pending.auto
      network = pending.network
    }
  }
  $effect(() => {
    if (info && !edited) untrack(() => sync())
  })
  onMount(() => {
    if (!checking) void inspectResolver()
    void updateCodecs()
  })

  const actions = {
    check: 'diagnosis.refresh',
    connect: 'health.review',
    network: 'health.setup',
    proxy: 'health.proxySettings',
    port: 'health.portSettings',
    help: 'health.help',
    codecs: 'codecs.check',
  } as const
  async function repair(issue: Issue) {
    switch (issue.action) {
      case 'proxy':
      case 'port':
        go('settings', '', issue.action)
        return
      case 'help':
        if (issue.codec) await codecHelp(issue.codec)
        return
      case 'codecs':
        void updateCodecs('check')
        return
      case 'network':
      case 'connect': {
        // Review existing controls first. Only Apply may commit a draft,
        // change the resolver or request elevation for a hosts entry.
        if (info?.blocker) {
          const hint =
            result.rows.game?.hint ?? (info.updating ? 'diagnosis.updateRunning' : 'health.gameSettings')
          toast(t(hint), false, undefined, true)
          return
        }
        if (info?.updating && issue.action === 'network') {
          toast(t('diagnosis.updateWait'), false, undefined, true)
          return
        }
        const target =
          issue.action === 'network' && !network ? networkOption?.querySelector('button') : applyButton
        if (target && !target.disabled) {
          target.focus({ preventScroll: true })
          target.scrollIntoView({ block: 'center' })
        } else {
          toast(
            t(result.rows.backup?.hint ?? result.rows.alias?.hint ?? 'health.retry'),
            false,
            undefined,
            true,
          )
        }
        return
      }
      case 'check':
        void inspectResolver()
    }
  }
  function focusGuide() {
    guide?.querySelector('button')?.focus({ preventScroll: true })
    guide?.scrollIntoView({ block: 'nearest' })
  }

  async function submit() {
    if (!canConnect || busy) return
    saving = true
    const ok = await changeResolver(true, auto, network)
    if (ok) {
      ui.filter = ''
      remember(false)
      edited = false
    } else if (changed) remember(true)
    if (ok) sync(true)
    saving = false
  }
  function beginUpdate() {
    confirm(t('diagnosis.update'), t('diagnosis.updateHint'), t('diagnosis.startUpdate'), async () => {
      saving = true
      await changeResolver('update')
      sync(true)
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
      sync(true)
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
      <button class="link row" disabled={busy} onclick={recheck}
        ><RefreshCw class={checking ? 'spin' : ''} />{t('diagnosis.refresh')}</button
      >
    </div>
  </div>
  <div class="health spread" data-level={result.level} role="status">
    {#if health.checking}<LoaderCircle class="spin" />
    {:else if result.level === 'ready'}<CircleCheck />
    {:else if result.level === 'limited'}<TriangleAlert />
    {:else}<CircleAlert />{/if}
    <div class="grow">
      <strong>{health.summary}</strong>
      {#if result.level === 'repair'}<small>{t('health.message')}</small>
      {:else if result.level === 'limited'}<small>{t('health.partial')}</small>{/if}
    </div>
    {#if !health.checking && result.issues.length}
      <button class="primary mini" onclick={focusGuide}
        >{t(result.required.length ? 'health.fix' : 'health.view')}</button
      >
    {/if}
  </div>
  <div class="columns">
    {#if info && !error}
      <div>
        <dl>
          {#each status as row}
            {@const Icon = row.icon}
            <div class="spread">
              <dt><Icon />{row.title}</dt>
              <dd class:good={row.ok} class:error={!row.ok && !row.waiting}>
                {row.value}{#if row.ok}<Check />{:else if !row.waiting}<CircleAlert />{/if}
              </dd>
            </div>
          {/each}
        </dl>
        <small>{t('diagnosis.upstreamHint')}</small>
        {#if !enabled && info.audit.verified && !info.updating}
          <p>{t('diagnosis.confirm')}</p>
        {/if}
      </div>
    {:else if error}
      <p role="alert">{t('health.report')}</p>
    {:else}
      <p>{t('diagnosis.wait')}</p>
    {/if}
    <div>
      {#if !health.checking && result.issues.length}
        <div class="guide" bind:this={guide}>
          <div class="spread">
            <h2>{t('health.guide')}</h2>
            {#if info && !error && decoders.report && !decoders.report.running}
              <span class="sub">{t('health.core', { count: 8 - result.required.length })}</span>
            {/if}
          </div>
          {#each result.issues as issue (issue.id)}
            <article>
              <div class="spread">
                <b>{issueTitle(issue)}</b>
                <button
                  class="link"
                  disabled={busy || (issue.action === 'codecs' && decoders.report?.running)}
                  aria-label={t(actions[issue.action]) + ' · ' + issueTitle(issue)}
                  onclick={() => repair(issue)}
                  >{t(actions[issue.action])} <span aria-hidden="true">›</span></button
                >
              </div>
              <small>{t(issue.hint)}</small>
            </article>
          {/each}
        </div>
      {/if}
      {#if info}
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
            <div class="option spread" bind:this={networkOption}>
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
            {#if changed}<button class="soft" disabled={busy} onclick={cancel}
                >{t('common.cancel')}</button
              >{/if}
            <button
              bind:this={applyButton}
              class="primary"
              disabled={!canConnect || busy || error}
              onclick={() => submit()}>{t(saving ? 'bridge.checking' : label)}</button
            >
          </div>
        </div>
      {/if}
    </div>
  </div>
  <CodecDiagnostics />
</section>

<style>
  .health {
    --tone: var(--sub);
    padding: 12px 16px;
    border-radius: 10px;
    background: color-mix(in srgb, var(--tone) 6%, var(--paper));
    border: 1px solid color-mix(in srgb, var(--tone) 24%, var(--paper));
    color: var(--tone);
    gap: 12px;
  }
  .health[data-level='ready'] {
    --tone: var(--connected);
  }
  .health[data-level='limited'] {
    --tone: var(--attention);
  }
  .health[data-level='repair'] {
    --tone: var(--danger);
  }
  .health :global(svg.lucide) {
    width: 21px;
    height: 21px;
  }
  .health small {
    color: var(--ink);
    margin-top: 2px;
  }
  .guide {
    font-size: 13px;
    border-bottom: 1px solid var(--line);
  }
  .guide h2 {
    font-size: 15px;
  }
  .guide article {
    padding: 11px 0;
  }
  .guide article + article {
    border-top: 1px solid var(--line);
  }
  .guide .spread {
    flex-wrap: wrap;
    gap: 6px;
  }
  .guide button:focus,
  .controls button.primary:focus,
  .option :global(button:focus) {
    outline: 2px solid var(--blue);
    outline-offset: 3px;
  }
  .columns {
    display: grid;
    grid-template-columns: minmax(0, 1.05fr) minmax(0, 1fr);
    gap: clamp(22px, 3vw, 52px);
    padding-block: 19px;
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
  section :global(.spin) {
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
