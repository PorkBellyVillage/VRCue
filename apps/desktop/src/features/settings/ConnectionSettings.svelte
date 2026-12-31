<script lang="ts">
  import { onMount } from 'svelte'
  import { t } from '../../i18n/index.svelte'
  import { indicator } from '../../lib/motion'
  import { Download, Network, Radio } from '@lucide/svelte'
  import { options } from '../../lib/format'
  import YouTubeLogin from './YouTubeLogin.svelte'
  import { handle, go, ui } from '../../lib/state.svelte'
  import Select from '../../components/Select.svelte'
  import type { Preferences, Snapshot } from '../../lib/types'
  import { api } from '../../lib/api'
  import Toggle from '../../components/Toggle.svelte'
  import ResolverSettings from './ResolverSettings.svelte'
  import Stepper from '../../components/Stepper.svelte'
  let { s, draft = $bindable() }: { s: Snapshot; draft: Preferences } = $props()
  let portInput: HTMLInputElement
  let proxyCheck: HTMLButtonElement
  onMount(() => {
    const target = ui.filter === 'proxy' ? proxyCheck : ui.filter === 'port' ? portInput : null
    target?.focus({ preventScroll: true })
    target?.scrollIntoView({ block: 'center' })
  })
  let checkId = 0
  let route = $state<string | null | undefined>(),
    checking = $state(false)
  const proxies = $derived([
    ['system', t('appearance.system')],
    ['manual', t('proxy.manualMode')],
    ['direct', t('proxy.direct')],
  ] as const)
  $effect(() => {
    void draft.host
    void draft.port
    void draft.protocol
    void draft.proxy
    route = undefined
    checkId++
  })
  async function test() {
    checking = true
    const id = ++checkId
    try {
      const r = await api.route($state.snapshot(draft))
      if (id === checkId) route = r.via
    } catch (e) {
      if (id === checkId) handle(e)
    } finally {
      checking = false
    }
  }
</script>

<section>
  <h2 class="section-title"><Download />{t('download.title')}</h2>
  <div class="spread">
    <div>{t('download.jobs')}<small>{t('download.priority')}</small></div>
    <Stepper label={t('download.jobsLabel')} min={1} max={8} bind:value={draft.jobs} />
  </div>
  <div class="spread">
    <div>{t('download.threads')}<small>{t('download.rangeHint')}</small></div>
    <Stepper label={t('download.threadsLabel')} min={1} max={32} bind:value={draft.threads} />
  </div>
  <div class="budget row">
    <Network />{t('download.budget', {
      total: Math.min(32, (draft.jobs || 0) * (draft.threads || 0)),
      jobs: draft.jobs || 0,
      threads: draft.threads || 0,
    })}{#if draft.jobs * draft.threads > 32}
      · {t('download.cap')}{/if}
  </div>
  <div class="spread">
    <div>{t('download.group')}<small>{t('download.groupHint')}</small></div>
    <button type="button" class="link" onclick={() => go('sources')}>{t('download.manage')}</button>
  </div>
  <div class="spread">
    <div>{t('download.limit')}<small>{t('download.limitHint')}</small></div>
    <div class="unit">
      <input
        aria-label={t('download.limit')}
        type="number"
        min="0"
        max="99999"
        step=".1"
        required
        bind:value={draft.limit}
      />MB/s
    </div>
  </div>
  <div class="spread">
    <div>{t('download.preload')}<small>{t('download.preloadHint')}</small></div>
    <Toggle label={t('download.preload')} value={draft.preload} change={(v) => (draft.preload = v)} />
  </div>
</section>
<section>
  <h2 class="section-title"><Network />{t('proxy.title')}</h2>
  <div class="segment sliding" use:indicator>
    {#each proxies as [key, label]}
      <button type="button" aria-pressed={draft.proxy === key} onclick={() => (draft.proxy = key)}
        >{label}</button
      >
    {/each}
  </div>
  {#if draft.proxy === 'manual'}
    <div class="row manual">
      <Select
        value={draft.protocol}
        label={t('proxy.protocol')}
        options={options([
          ['http', 'HTTP'],
          ['socks5', 'SOCKS5'],
        ])}
        change={(v) => (draft.protocol = v === 'socks5' ? 'socks5' : 'http')}
      />
      <input aria-label={t('proxy.host')} placeholder="127.0.0.1" required bind:value={draft.host} />
      <input
        aria-label={t('proxy.port')}
        placeholder={t('proxy.portPlaceholder')}
        type="number"
        min="1"
        max="65535"
        required
        bind:value={draft.port}
      />
    </div>
  {/if}
  <small
    >{draft.proxy === 'system'
      ? t('proxy.systemHint')
      : draft.proxy === 'manual'
        ? t('proxy.manualHint')
        : t('proxy.directHint')}
    {t('proxy.afterSave')}</small
  >
  <div class="spread">
    <span class="sub break"
      >{route === undefined
        ? t('proxy.testHint')
        : t('proxy.result', { via: route ?? t('proxy.direct') })}</span
    ><button bind:this={proxyCheck} type="button" class="link" disabled={checking} onclick={test}
      >{checking ? t('proxy.checking') : t('proxy.check')}</button
    >
  </div>
</section>
<section>
  <h2 class="section-title"><Radio />{t('vr.title')}</h2>
  <ResolverSettings />
  <div class="spread">
    <div>{t('vr.watch')}<small>{t('vr.watchHint')}</small></div>
    <Toggle label={t('vr.watch')} value={draft.watch} change={(v) => (draft.watch = v)} />
  </div>
  <div class="spread">
    <div>
      {t('vr.port')}<small
        >{t('vr.portHint', { address: s.port ? '127.0.0.1:' + s.port : t('service.down') })}</small
      >
    </div>
    <input
      bind:this={portInput}
      class="port"
      aria-label={t('vr.port')}
      type="number"
      min="1024"
      max="65535"
      required
      bind:value={draft.mediaPort}
    />
  </div>
  <div class="connection">
    <div class="spread">
      <b>{t('vr.latest')}</b><button
        type="button"
        class="link"
        onclick={() => go('logs', '', 'playback')}>{t('vr.logs')}</button
      >
    </div>
    <div class="spread">
      <span>{t('vr.reads')}</span><strong>{t('vr.requests', { count: s.vrchat })}</strong>
    </div>
    <div class="spread">
      <span>{t('vr.players')}</span><strong>{t('vr.requests', { count: s.players })}</strong>
    </div>
    <small>{t('vr.hint')}</small>
  </div>
</section>
<YouTubeLogin {s} bind:draft />
