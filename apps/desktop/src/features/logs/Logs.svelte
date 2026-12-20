<script lang="ts">
  import { t } from '../../i18n/index.svelte'
  import { scrollToTop } from '../../lib/state.svelte'
  import { untrack } from 'svelte'
  import { Download, Search, Copy, FolderOpen, Pause, Play, RefreshCw, X } from '@lucide/svelte'
  import Select from '../../components/Select.svelte'
  import Pager from '../../components/Pager.svelte'
  import { api } from '../../lib/api'
  import { options } from '../../lib/format'
  import { handle, toast, ui } from '../../lib/state.svelte'
  import type { LogFilter, LogPage } from '../../lib/types'

  import LogTable from './LogTable.svelte'
  let log = $state.raw<LogPage>({ rows: [], total: 0, retained: 0, failures: 0 })
  const levelFilter = untrack(() => ['ALERT', 'WARN', 'ERROR'].includes(ui.filter))
  let q = $state(''),
    level = $state(untrack(() => (levelFilter ? ui.filter : ''))),
    area = $state(untrack(() => (levelFilter ? '' : ui.filter))),
    period = $state('0'),
    offset = $state(0),
    pauseAt = $state(0),
    json = $state(false)
  let ids = $state<string[]>([]),
    force = $state(0),
    search: HTMLInputElement
  let filter = $derived<LogFilter>({
    q,
    level,
    area,
    before: pauseAt,
    offset,
    since: Number(period) ? (pauseAt || Date.now()) - Number(period) * 3600000 : 0,
  })
  const levels = $derived(
    options([
      ['', t('logs.allLevels')],
      ['ALERT', t('alerts.both')],
      ['INFO', t('logs.INFO')],
      ['WARN', t('logs.WARN')],
      ['ERROR', t('logs.ERROR')],
    ]),
  )
  const periods = $derived(
    options([
      ['0', t('logs.allTime')],
      ['1', t('logs.hour')],
      ['24', t('logs.day')],
      ['168', t('logs.week')],
    ]),
  )
  const areas = $derived([
    { value: '', label: t('logs.allAreas') },
    ...(
      [
        'system',
        'sources',
        'download',
        'resolver',
        'cache',
        'storage',
        'playback',
        'proxy',
        'stats',
      ] as const
    ).map((value) => ({ value, label: t(`area.${value}`) })),
  ])
  let all = $derived(log.rows.length > 0 && log.rows.every((r) => ids.includes(r.id)))
  let active = $derived(Boolean(level || area || q || period !== '0'))
  let count = $derived(ids.length || log.total)
  let action = $derived(
    t(ids.length ? 'logs.copySelected' : active ? 'logs.copyFiltered' : 'logs.copyAll'),
  )
  let running = $state(false)
  let seq = 0
  $effect(() => {
    const request = { ...filter }
    const generation = ++seq
    const refresh = async () => {
      try {
        const result = await api.logs({
          ...request,
          since: Number(period) ? (request.before || Date.now()) - Number(period) * 3600000 : 0,
        })
        if (generation === seq) log = result
      } catch (e) {
        if (generation === seq) handle(e)
      }
    }
    void force
    const delay = q ? setTimeout(refresh, 150) : undefined
    if (!q) void refresh()
    const timer = pauseAt
      ? undefined
      : setInterval(() => {
          if (!document.hidden) refresh()
        }, 1300)
    return () => {
      seq++
      clearTimeout(delay)
      clearInterval(timer)
    }
  })
  function reset() {
    offset = 0
    ids = []
  }
  function pause() {
    pauseAt = pauseAt || Date.now()
  }
  function resume() {
    pauseAt = 0
    reset()
  }
  function choose(id: string) {
    pause()
    ids = ids.includes(id) ? ids.filter((i) => i !== id) : [...ids, id]
  }
  function choosePage() {
    pause()
    const values = log.rows.map((r) => r.id)
    ids = all ? ids.filter((i) => !values.includes(i)) : [...new Set([...ids, ...values])]
  }
  async function send(save = false, single?: string) {
    if (running || !count) return
    running = true
    const before = pauseAt || Date.now()
    const data = single
      ? { ids: [single] }
      : {
          ...filter,
          offset: 0,
          ids,
          before,
          since: Number(period) ? before - Number(period) * 3600000 : 0,
        }
    try {
      if (save) {
        const { path, count } = await api.exportLogs(data, json)
        toast(t('logs.exported', { count, file: path.split(/[\\/]/).at(-1) || '' }), false, 'exports')
      } else {
        const copied = await api.copyLogs(data)
        toast(t('logs.copied', { count: copied }))
      }
    } catch (e) {
      handle(e)
    } finally {
      running = false
    }
  }
  function keys(e: KeyboardEvent) {
    if (ui.confirm || ui.add || ui.media || !e.ctrlKey) return
    const k = e.key.toLowerCase()
    if (k === 'f') {
      e.preventDefault()
      search.focus()
      search.select()
    }
    if (k === 'c' && !window.getSelection()?.toString() && document.activeElement !== search) {
      e.preventDefault()
      send()
    }
    if (k === 'e') {
      e.preventDefault()
      send(true)
    }
  }
</script>

<svelte:window onkeydown={keys} />
<section aria-label={t('logs.title')}>
  <div class="page-head">
    <div class="title-line">
      <h1>{t('logs.title')}</h1>
      <span class="count">{t('logs.count', { count: log.total })}</span>
    </div>
    <div class="tools">
      <button class="line" title={t('logs.open')} onclick={() => api.folder('logs').catch(handle)}
        ><FolderOpen />{t('logs.folder')}</button
      >
      <button class="soft" onclick={() => send()} disabled={!count || running} title={t('logs.copyHint')}
        ><Copy />{action}</button
      >
      <div class="export">
        <button
          class="primary"
          onclick={() => send(true)}
          disabled={!count || running}
          title={t('logs.exportHint')}
          ><Download />{t(ids.length ? 'logs.exportSelected' : 'logs.exportAll')}</button
        >
        <Select
          label={t('logs.format')}
          value={json ? 'jsonl' : 'txt'}
          change={(v) => (json = v === 'jsonl')}
          options={options([
            ['txt', 'TXT'],
            ['jsonl', 'JSONL'],
          ])}
        />
      </div>
    </div>
  </div>
  <div class="spread filterbar">
    <div class="tools">
      <label class="searchbox"
        ><Search /><input
          bind:this={search}
          type="search"
          placeholder={t('logs.placeholder')}
          aria-label={t('logs.search')}
          bind:value={q}
          oninput={reset}
        /></label
      >
      <Select
        label={t('logs.level')}
        options={levels}
        value={level}
        change={(v) => {
          level = v
          reset()
        }}
      />
      <Select
        label={t('logs.module')}
        options={areas}
        value={area}
        change={(v) => {
          area = v
          reset()
        }}
      />
      <Select
        label={t('logs.period')}
        options={periods}
        value={period}
        change={(v) => {
          period = v
          reset()
        }}
      />
      {#if active}<button
          class="icon"
          title={t('common.resetFilters')}
          aria-label={t('common.resetFilters')}
          onclick={() => {
            q = level = area = ''
            period = '0'
            reset()
          }}><X /></button
        >{/if}
    </div>
    <div class="row follow">
      <button
        class="icon"
        title={t('logs.refresh')}
        aria-label={t('logs.refresh')}
        onclick={() => {
          force++
          if (pauseAt) pauseAt = Date.now()
        }}><RefreshCw /></button
      >
      <button
        class="live"
        class:paused={pauseAt > 0}
        onclick={() => (pauseAt ? resume() : pause())}
        title={t('logs.pauseHint')}
      >
        {#if pauseAt}<Play />{t('logs.live')}{:else}<Pause />{t('logs.pause')}{/if}
      </button>
    </div>
  </div>
  {#if log.failures}<p class="error">{t('logs.failures', { count: log.failures })}</p>{/if}
  {#if ids.length}
    <div class="selection row">
      <b>{t('logs.chosen', { count: ids.length })}</b><button class="link" onclick={() => (ids = [])}
        >{t('logs.clear')}</button
      >
    </div>
  {/if}
  <LogTable {log} {ids} {all} {active} {choose} {choosePage} copy={(id) => send(false, id)} />
  <Pager
    {offset}
    total={log.total}
    size={100}
    change={(v) => {
      pause()
      offset = v
      scrollToTop()
    }}
  />
  <div class="logfoot spread">
    <span>{t('logs.hint', { days: t('common.days', { count: ui.summary?.prefs.logDays || 0 }) })}</span>
    <button class="link" onclick={() => api.folder('exports').catch(handle)}
      >{t('logs.openExports')}</button
    >
  </div>
</section>

<style>
  .filterbar {
    padding: 15px 0;
    border-top: 1px solid var(--line);
    flex-wrap: wrap;
  }
  .follow {
    margin-left: auto;
    color: var(--sub);
  }
  .live {
    font-size: 13px;
    font-weight: 600;
    gap: 6px;
    min-height: 32px;
  }
  .live.paused {
    color: var(--blue);
  }
  .selection {
    animation: appear 0.2s var(--ease);
    font-size: 13px;
    color: var(--blue);
    padding: 10px 14px;
    background: var(--pale);
  }
  .export {
    display: flex;
    align-items: center;
  }
  .export button {
    border-radius: 8px 0 0 8px;
  }
  .export :global(.select) {
    min-width: 0;
    width: 79px;
  }
  .export :global(.trigger) {
    background: var(--action);
    color: var(--on-action);
    border: 0;
    border-left: 1px solid color-mix(in srgb, var(--on-action) 30%, transparent);
    gap: 0;
    padding: 0 8px;
    font-size: 12px;
    border-radius: 0 8px 8px 0;
  }
  .export :global(.trigger:hover) {
    color: var(--on-action);
  }
  .logfoot {
    color: var(--sub);
    font-size: 12px;
    padding: 20px 0;
    gap: 18px;
  }
  @media (max-width: 980px) {
    .filterbar :global(.select) {
      min-width: 98px;
    }
  }
  @media (max-width: 700px) {
    .logfoot {
      flex-wrap: wrap;
    }
  }
</style>
