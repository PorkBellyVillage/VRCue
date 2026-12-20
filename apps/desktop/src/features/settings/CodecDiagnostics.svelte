<script lang="ts">
  import { onMount } from 'svelte'
  import { Check, CircuitBoard, Download, ExternalLink, RefreshCw, X } from '@lucide/svelte'
  import Toggle from '../../components/Toggle.svelte'
  import { t, type MessageKey } from '../../i18n/index.svelte'
  import { api } from '../../lib/api'
  import type { Codec, CodecAction, CodecItem, CodecReport } from '../../lib/types'

  const names: Record<Codec, string> = {
    vp9: 'VP9',
    av1: 'AV1',
    hevc: 'H.265 / HEVC',
    ac3: 'AC-3 / Dolby Digital',
    mpeg2: 'MPEG-2',
    vorbis: 'Ogg Vorbis',
    h264: 'H.264 / AVC',
    aac: 'AAC',
  }
  let report = $state<CodecReport>()
  let pending = $state(false)
  let error = $state<MessageKey>()
  const items = $derived(report?.items ?? [])
  const ready = $derived(items.filter((i) => i.status === 'ready').length)
  const canInstall = $derived(items.some((i) => i.free && showHelp(i)))
  const current = $derived(items.find((i) => i.status === 'installing'))
  const queued = $derived(items.some((i) => i.status === 'queued'))
  let request = 0

  function showHelp(item: CodecItem) {
    return ['missing', 'failed', 'timeout', 'noWinget', 'unverified', 'cancelled'].includes(item.status)
  }
  function label(item: CodecItem): MessageKey {
    if (item.status === 'missing' && !item.free) {
      if (item.codec === 'hevc') return 'codecs.paid'
      if (item.codec === 'ac3') return 'codecs.oem'
      return 'codecs.mediaPack'
    }
    return `codecs.${item.status}`
  }
  async function help(codec: Codec) {
    error = undefined
    try {
      await api.codecHelp(codec)
    } catch {
      error = 'codecs.openFailed'
    }
  }
  async function update(action?: CodecAction) {
    if (pending) return
    const id = ++request
    if (action) pending = true
    try {
      const next = await (action ? api.codecAction(action) : api.codecStatus())
      if (id !== request) return
      report = next
      if (action || error === 'codecs.readFailed') error = undefined
    } catch {
      if (id === request) error = action ? 'codecs.actionFailed' : 'codecs.readFailed'
    } finally {
      if (action) pending = false
    }
  }
  export function recheck() {
    if (!report?.running) void update('check')
  }
  onMount(() => {
    void update()
    const timer = setInterval(() => {
      if (!document.hidden && report?.running) void update()
    }, 500)
    return () => clearInterval(timer)
  })
</script>

<section aria-label={t('codecs.title')}>
  <div class="spread wrap-tools">
    <h2 class="section-title">
      <CircuitBoard />{t('codecs.title')}
      {#if report}
        <span class="count" role="status">{t('codecs.count', { ready, total: items.length })}</span>
      {/if}
    </h2>
    <div class="tools">
      {#if report?.running}
        <button
          class="soft mini"
          disabled={pending || report.cancelling}
          onclick={() => update('cancel')}
        >
          <X />{t(report.cancelling ? 'codecs.stopping' : 'codecs.cancel')}
        </button>
      {:else}
        <button class="link" disabled={pending} onclick={recheck}>
          <RefreshCw />{t('codecs.check')}
        </button>
        {#if canInstall}
          <button class="soft mini" disabled={pending} onclick={() => update('install')}>
            <Download />{t('codecs.install')}
          </button>
        {/if}
      {/if}
      {#if report}
        <div class="row auto">
          {t('codecs.auto')}
          <Toggle
            label={t('codecs.auto')}
            value={report.automatic}
            disabled={pending || report.cancelling || (report.running && !report.automatic)}
            change={(on) => void update(on ? 'enable' : 'disable')}
          />
        </div>
      {/if}
    </div>
  </div>
  <p class="sub">{t('codecs.hint')}</p>
  {#if error}<p class="error" role="alert">{t(error)}</p>{/if}
  {#if report}
    <dl>
      {#each items as item (item.codec)}
        {@const link = showHelp(item)}
        <div class="spread">
          <dt>{names[item.codec]}</dt>
          <dd class:good={item.status === 'ready'} class:attention={item.status === 'unknown'}>
            {#if link}
              <button
                class="link"
                onclick={() => help(item.codec)}
                aria-label={t(item.free || item.codec === 'hevc' ? 'codecs.store' : 'codecs.help', {
                  name: names[item.codec],
                })}
              >
                {t(label(item))}<ExternalLink />
              </button>
            {:else}
              {t(label(item))}
              {#if item.status === 'ready'}<Check />{/if}
            {/if}
          </dd>
        </div>
      {/each}
    </dl>
    {#if current || queued}
      <p class="blue" role="status">
        {current ? t('codecs.active', { name: names[current.codec] }) : t('codecs.wait')}
        {t('codecs.cancelHint')}
      </p>
    {:else if items.some((i) => i.status === 'cancelled')}
      <p class="sub">{t('codecs.stopped')}</p>
    {:else if items.some((i) => ['failed', 'noWinget', 'timeout', 'unverified'].includes(i.status))}
      <p class="sub">{t('codecs.retry')}</p>
    {/if}
  {/if}
</section>

<style>
  section {
    border-top: 1px solid var(--line);
    padding: 18px 0 24px;
    font-size: 13px;
  }
  .wrap-tools {
    flex-wrap: wrap;
    min-height: 31px;
  }
  .tools {
    gap: 14px;
  }
  .auto {
    border-left: 1px solid var(--line);
    padding-left: 14px;
    font-weight: 550;
  }
  p {
    margin-top: 7px;
    line-height: 1.6;
  }
  dl {
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    margin: 14px 0 0;
    gap: 1px;
    border: 1px solid var(--line);
    border-radius: 11px;
    background: var(--line);
    overflow: hidden;
  }
  dl > div {
    padding: 11px 14px;
    background: var(--paper);
    flex-wrap: wrap;
    row-gap: 3px;
  }
  dt {
    font-weight: 550;
  }
  dd {
    margin: 0 0 0 auto;
    display: flex;
    align-items: center;
    gap: 5px;
    color: var(--sub);
  }
  .good {
    color: var(--connected);
  }
  .attention {
    color: var(--attention);
  }
  dd :global(svg) {
    width: 15px;
    height: 15px;
  }
  @media (max-width: 1050px) {
    dl {
      grid-template-columns: repeat(2, minmax(0, 1fr));
    }
  }
</style>
