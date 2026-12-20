<script lang="ts">
  import { t, groupName } from '../../i18n/index.svelte'
  import { SvelteSet } from 'svelte/reactivity'
  import { FolderOpen, Search, Plus, X, ListChecks, Trash2, Eraser } from '@lucide/svelte'
  import { api } from '../../lib/api'
  import { ui, handle, confirm, run, scrollToTop, toast } from '../../lib/state.svelte'
  import { options } from '../../lib/format'
  import LibraryTable from './LibraryTable.svelte'
  import Select from '../../components/Select.svelte'
  import type { Snapshot } from '../../lib/types'
  let { s }: { s: Snapshot } = $props()
  let q = $state(''),
    offset = $state(0),
    count = $state(0),
    order = $state('recent')
  const filters = $derived(
    options([
      ['', t('library.allStatus')],
      ['keep', t('bucket.keep')],
      ['temp', t('bucket.temp')],
      ['expired', t('library.expired')],
      ['partial', t('bucket.partial')],
      ['failed', t('library.failed')],
    ]),
  )
  const orders = $derived(
    options([
      ['recent', t('library.recent')],
      ['created', t('library.newest')],
      ['size', t('library.largest')],
    ]),
  )
  let groups = $derived([
    { label: t('library.allSources'), value: '' },
    ...s.groups.map((g) => ({ label: groupName(g.key, g.name), value: g.key })),
  ])
  let managing = $state(false)
  let scanning = $state(false)
  const selected = new SvelteSet<string>()
  function resetSelection() {
    offset = 0
    selected.clear()
  }
  async function cleanInvalid() {
    scanning = true
    try {
      const [count] = await api.cleanInvalid(true)
      if (!count) return toast(t('library.noInvalid'))
      confirm(
        t('library.cleanInvalid'),
        t('library.invalidHint', { count }),
        t('library.cleanConfirm'),
        async () => {
          await run(async () => {
            const [removed] = await api.cleanInvalid(false)
            toast(t('library.cleanedInvalid', { count: removed }))
          })
        },
      )
    } catch (e) {
      handle(e)
    } finally {
      scanning = false
    }
  }
  function deleteSelected() {
    const ids = [...selected]
    confirm(
      t('library.deleteSelected'),
      t('library.deleteHint', { count: ids.length }),
      t('library.deleteConfirm'),
      async () => {
        await run(async () => {
          const [count, skipped] = await api.deleteSelected(ids)
          selected.clear()
          toast(
            t(skipped ? 'library.skipped' : 'library.deleted', { count, skipped }),
            false,
            undefined,
            !!skipped,
          )
        })
      },
    )
  }
  function reset() {
    resetSelection()
    q = ''
    ui.group = ui.filter = ''
  }
</script>

<div class="page-head">
  <div class="title-line">
    <h1>{t('nav.cache')}</h1>
    <span class="count">{t('common.videos', { count })}</span>
  </div>
  <div class="tools">
    {#if managing}
      <span class="count" aria-live="polite">{t('library.selected', { count: selected.size })}</span>
      <button class="line" disabled={!selected.size} onclick={() => selected.clear()}
        >{t('library.deselect')}</button
      >
      <button class="danger" disabled={!selected.size} onclick={deleteSelected}
        ><Trash2 />{t('library.deleteSelected')}</button
      >
      <button
        class="soft"
        onclick={() => {
          managing = false
          selected.clear()
        }}>{t('library.done')}</button
      >
    {:else}
      <button class="line" disabled={scanning} onclick={cleanInvalid}
        ><Eraser />{t('library.cleanInvalid')}</button
      >
      <button class="line" onclick={() => (managing = true)}><ListChecks />{t('library.manage')}</button>
      <button class="line" onclick={() => api.folder('cache').catch(handle)}
        ><FolderOpen />{t('common.cacheFolder')}</button
      >
      <button class="primary" onclick={() => (ui.add = true)}><Plus />{t('library.add')}</button>
    {/if}
  </div>
</div>
<div class="tools filter">
  <label class="searchbox"
    ><Search /><input
      type="search"
      aria-label={t('library.search')}
      placeholder={t('library.searchHint')}
      bind:value={q}
      oninput={resetSelection}
    /></label
  >
  <Select
    label={t('library.bySource')}
    value={ui.group}
    change={(v) => {
      resetSelection()
      ui.group = v
    }}
    options={groups}
  />
  <Select
    label={t('library.byStatus')}
    value={ui.filter}
    change={(v) => {
      resetSelection()
      ui.filter = v
    }}
    options={filters}
  />
  {#if ui.filter || q || ui.group}<button
      class="icon"
      title={t('common.reset')}
      aria-label={t('common.resetFilters')}
      onclick={reset}><X /></button
    >{/if}
  <div class="order">
    <Select
      label={t('library.order')}
      value={order}
      options={orders}
      change={(v) => {
        offset = 0
        order = v
      }}
    />
  </div>
</div>
<LibraryTable
  {reset}
  selection={managing ? selected : undefined}
  query={{ q, offset, order, filter: ui.filter, group: ui.group }}
  page={(v) => {
    offset = v
    scrollToTop()
  }}
  changed={(v) => (count = v)}
/>

<style>
  .filter {
    padding: 16px 0;
    border-top: 1px solid var(--line);
  }
  .order {
    margin-left: auto;
  }
</style>
