<script lang="ts">
  import { t, groupName } from '../../i18n/index.svelte'
  import {
    Play,
    Pause,
    RotateCw,
    ChevronRight,
    CircleCheck,
    FolderOpen,
    SearchX,
    FileVideo,
  } from '@lucide/svelte'
  import type { Library, LibraryQuery, Media } from '../../lib/types'
  import { api } from '../../lib/api'
  import { ui, run, handle, go } from '../../lib/state.svelte'
  import { bytes, percent, policy, statusLabel, time } from '../../lib/format'
  import { initialRows } from '../../lib/initial-rows.svelte'
  import Thumbnail from './Thumbnail.svelte'
  import Pager from '../../components/Pager.svelte'

  let {
    query,
    page,
    changed,
    selection,
    reset,
  }: {
    selection?: Set<string>
    query: LibraryQuery
    reset?: () => void
    page?: (offset: number) => void
    changed?: (total: number) => void
  } = $props()
  let results = $state.raw<Library>({ items: [], total: 0 })
  const rows = initialRows(() => results.items, 60)
  let loading = $state(true),
    sequence = 0
  let revision = $derived(ui.summary?.revision)
  let minute = $derived(Math.floor((ui.summary?.uptime || 0) / 60))
  $effect(() => {
    const request = { ...query }
    void revision
    void minute
    void ui.serial
    const seq = ++sequence
    async function load() {
      try {
        const data = await api.library(request)
        if (seq !== sequence) return
        results = data
        changed?.(data.total)
        if (request.offset && request.offset >= data.total) page?.(0)
      } catch (e) {
        if (seq === sequence) handle(e)
      } finally {
        if (seq === sequence) loading = false
      }
    }
    const timer = request.q ? setTimeout(load, 120) : undefined
    if (!request.q) void load()
    return () => {
      sequence++
      clearTimeout(timer)
    }
  })
  function selectable(item: Media) {
    return !item.active && !item.busy && !['resolving', 'downloading'].includes(item.status)
  }
  const eligible = $derived(results.items.filter(selectable))
  const picked = $derived(eligible.filter((item) => selection?.has(item.id)).length)
  function selectPage(checked: boolean) {
    for (const { id } of eligible) {
      if (checked) selection?.add(id)
      else selection?.delete(id)
    }
  }
  function toggle(id: string) {
    if (selection?.has(id)) selection.delete(id)
    else selection?.add(id)
  }
  function task(item: Media, act: 'resume' | 'pause') {
    run(() => api.task(item.id, act))
  }
</script>

<div class="table-scroll">
  <div class="grid table-label">
    {#if selection}
      <label class="row"
        ><input
          type="checkbox"
          disabled={!eligible.length}
          checked={!!picked && picked === eligible.length}
          indeterminate={picked > 0 && picked < eligible.length}
          onchange={(e) => selectPage(e.currentTarget.checked)}
        />{t('library.selectPage')}</label
      >
    {:else}<span>{t('library.video')}</span>{/if}<span>{t('library.source')}</span><span
      >{t('library.state')}</span
    ><span>{t('library.size')}</span><span
      >{query.taskList ? t('library.progress') : t('library.served')}</span
    ><span>{t('library.retention')}</span><span></span>
  </div>
  {#each rows.visible as item (item.id)}
    <div class="grid entry" class:picked={selection?.has(item.id)}>
      <div class="identity row">
        {#if selection}
          <input
            type="checkbox"
            aria-label={t('library.select', { title: item.title })}
            disabled={!selectable(item)}
            checked={selection.has(item.id)}
            onchange={() => toggle(item.id)}
          />
        {/if}
        <button
          class="item"
          title={item.title}
          disabled={!!selection && !selectable(item)}
          onclick={() => (selection ? toggle(item.id) : (ui.media = item))}
        >
          <Thumbnail {item} />
          <span class="ell">{item.title}</span>
        </button>
      </div>
      <span class="ell" title={item.host}>{groupName(item.group, item.source)}</span>
      <span
        class="row state"
        class:error={item.status === 'failed'}
        class:blue={item.status === 'downloading'}
        title={item.error}
      >
        {#if item.status === 'complete'}<CircleCheck />{:else}<i></i>{/if}
        {item.status === 'complete' && item.bucket === 2
          ? t('library.expired')
          : statusLabel(item.status)}
      </span>
      <span class="amount"
        >{bytes(item.saved)} <small>/ {item.size ? bytes(item.size) : t('library.unknown')}</small></span
      >
      {#if query.taskList}
        <div class="progress" title={percent(item.saved, item.size) + '%'}>
          <div style:clip-path={'inset(0 ' + (100 - percent(item.saved, item.size)) + '% 0 0)'}></div>
        </div>
      {:else}
        <span class="ell" title={time(item.played)}>{time(item.played).slice(0, 11)}</span>
      {/if}
      <span class="ell">{policy(item.policy)}</span>
      <div class="actions">
        {#if selection}
          {#if selection.has(item.id)}<CircleCheck class="blue" />{/if}
        {:else}
          {#if item.status === 'failed' || item.status === 'paused'}
            <button
              class="icon"
              title={t('library.resume')}
              aria-label={t('library.resumeTask')}
              onclick={() => task(item, 'resume')}
              >{#if item.status === 'paused'}<Play />{:else}<RotateCw />{/if}</button
            >
          {:else if item.status === 'complete'}
            <button
              class="icon"
              title={t('library.locate')}
              aria-label={t('library.locate')}
              onclick={() => api.folder('item', item.id).catch(handle)}><FolderOpen /></button
            >
          {:else}
            <button
              class="icon"
              title={item.active ? t('library.playing') : t('library.pause')}
              aria-label={t('library.pauseTask')}
              disabled={item.active}
              onclick={() => task(item, 'pause')}><Pause /></button
            >
          {/if}
          <button
            class="icon"
            title={t('library.details')}
            aria-label={t('library.details')}
            onclick={() => (ui.media = item)}><ChevronRight /></button
          >
        {/if}
      </div>
      {#if item.error}<div class="issue error ell" title={item.error}>{item.error}</div>{/if}
    </div>
  {:else}
    {#if !loading}
      <div class="empty">
        {#if query.q || query.filter || query.group}
          <SearchX />
          <h3>{t('library.none')}</h3>
          <button class="link" onclick={reset}>{t('library.showAll')}</button>
        {:else}
          <FileVideo />
          <h3>{query.taskList ? t('library.noTasks') : t('library.empty')}</h3>
          <p>
            {t('library.emptyHint')}
            {ui.summary?.prefs.watch ? t('library.sourcesHint') : ''}
          </p>
        {/if}
      </div>
    {/if}
  {/each}
  {#if rows.space}<div aria-hidden="true" style:height={rows.space + 'px'}></div>{/if}
</div>
{#if query.taskList && results.total > 20}
  <button class="link more" onclick={() => go('cache')}
    >{t('library.more', { count: results.total })}<ChevronRight /></button
  >
{:else if page}
  <Pager offset={query.offset || 0} total={results.total} change={page} />
{/if}

<style>
  .grid {
    display: grid;
    min-width: 800px;
    grid-template-columns:
      minmax(210px, 2fr) minmax(88px, 1fr) 105px minmax(128px, 1.3fr) minmax(100px, 1fr)
      minmax(75px, 0.8fr) 66px;
    align-items: center;
    padding: 0 12px;
    gap: 14px;
  }
  .entry {
    border-bottom: 1px solid var(--line);
    font-size: 13px;
    min-height: 60px;
    padding-block: 10px;
    row-gap: 5px;
    transition: background-color var(--row-hover);
    content-visibility: auto;
    contain-intrinsic-block-size: auto 60px;
  }
  .entry:is(:hover, :focus-within) {
    background-color: var(--wash);
    --thumb-scale: var(--cover-zoom);
  }
  .actions button:last-child :global(svg) {
    transition:
      transform var(--row-hover),
      color var(--row-hover);
  }
  .entry:is(:hover, :focus-within) .actions button:last-child :global(svg) {
    transform: var(--row-nudge);
    color: var(--blue);
  }
  .identity {
    min-width: 0;
  }
  .entry.picked {
    background: var(--pale);
  }
  .entry .item {
    flex: 1;
    justify-content: flex-start;
    gap: 12px;
    min-width: 0;
    font-weight: 600;
    text-align: left;
  }
  .state {
    gap: 6px;
    white-space: nowrap;
  }
  .state :global(svg.lucide) {
    height: 15px;
    width: 15px;
    color: var(--ok);
  }
  .state i {
    width: 7px;
    height: 7px;
    flex-shrink: 0;
    border-radius: 50%;
    background: currentColor;
  }
  .progress {
    height: 11px;
    background: var(--track);
    mask-image: repeating-linear-gradient(90deg, black 0 4px, transparent 4px 6px);
  }
  .progress div {
    height: 100%;
    background: var(--blue);
    transition: clip-path 250ms var(--ease);
  }
  .amount {
    white-space: nowrap;
    font-weight: 570;
  }
  .amount small {
    font-size: 12px;
  }
  .actions {
    display: flex;
    justify-content: flex-end;
  }
  .issue {
    grid-column: 1/-1;
    font-size: 12px;
  }
  .more {
    margin-top: 17px;
  }
  @media (max-width: 1040px) {
    .grid {
      gap: 8px;
      grid-template-columns: minmax(176px, 2fr) minmax(78px, 1fr) 105px 129px 92px 75px 62px;
      min-width: 790px;
    }
    .identity {
      min-width: 0;
    }
    .entry.picked {
      background: var(--pale);
    }
    .entry .item {
      flex: 1;
      gap: 7px;
    }
  }
</style>
