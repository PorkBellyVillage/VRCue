<script lang="ts">
  import { t, groupName } from '../../i18n/index.svelte'
  import { indicator } from '../../lib/motion'
  import { Folder, Search, Plus, Undo2 } from '@lucide/svelte'
  import { api } from '../../lib/api'
  import { ui, handle, refresh, toast, confirm } from '../../lib/state.svelte'
  import { bytes, total, policy, rules } from '../../lib/format'
  import type { GroupChange, Domain, Sources, Group } from '../../lib/types'
  import Select from '../../components/Select.svelte'
  import Modal from '../../components/Modal.svelte'
  import DomainList from './DomainList.svelte'
  import GroupFolder from './GroupFolder.svelte'
  import GroupDownloadDialog from './GroupDownloadDialog.svelte'
  let data = $state.raw<Sources>({ groups: [], domains: [], canUndo: false })
  let key = $state('pending'),
    q = $state(''),
    selected = $state<string[]>([])
  let dialog = $state<'create' | 'rename' | 'host' | 'download' | ''>(''),
    text = $state(''),
    hostList = $state<string[]>([])
  let first = true,
    generation = 0
  let query = $derived(q.trim().toLowerCase())
  let visible = $derived(
    data.groups.filter(
      (g) =>
        groupName(g.key, g.name).toLowerCase().includes(query) ||
        data.domains.some((d) => d.info.group === g.key && d.info.host.includes(query)),
    ),
  )
  let current = $derived(visible.find((g) => g.key === key) || visible[0])
  let rows = $derived(
    current
      ? members(current).filter(
          (d) =>
            groupName(current.key, current.name).toLowerCase().includes(query) ||
            d.info.host.includes(query),
        )
      : [],
  )
  let destinations = $derived([
    ...data.groups
      .filter((g) => g.key !== current?.key)
      .map((g) => ({ label: groupName(g.key, g.name), value: g.key })),
    { label: t('sources.createMore'), value: '+' },
  ])
  let stats = $derived(current ? sum(members(current)) : sum([]))
  function members(g: Group) {
    return data.domains.filter((d) => d.info.group === g.key)
  }
  function sum(entries: Domain[]) {
    const sizes = [0, 1, 2, 3].map((i) => total(entries.map((d) => d.bytes[i])))
    const counts = [0, 1, 2, 3].map((i) => total(entries.map((d) => d.counts[i])))
    return { sizes, counts, bytes: total(sizes), count: total(counts) }
  }
  async function load() {
    try {
      const request = ++generation
      const value = await api.sources()
      if (request !== generation) return
      data = value
      if (first) {
        key = ui.group || data.groups.find((g) => g.key === 'pypy')?.key || 'pending'
        first = false
      }
    } catch (e) {
      handle(e)
    }
  }
  let revision = -1
  $effect(() => {
    const r = ui.summary?.revision || 0
    if (revision !== r) {
      revision = r
      void load()
    }
  })
  function choose(id: string) {
    key = id
    selected = []
  }
  function open(type: typeof dialog, hosts: string[] = []) {
    dialog = type
    text = type === 'rename' ? current.name : ''
    hostList = hosts
  }
  async function edit(change: GroupChange) {
    try {
      const result = await api.editGroup(change)
      if (change.action !== 'domainPolicy') key = result.key
      if (change.action !== 'download') {
        if (change.action !== 'domainPolicy') selected = []
        q = ''
      }
      dialog = ''
      await load()
      await refresh()
      toast(
        result.deferred
          ? t('sources.deferred', { count: result.deferred })
          : change.action === 'undo'
            ? t('sources.undone')
            : change.action === 'download'
              ? t('settings.saved')
              : t('sources.updated'),
      )
    } catch (e) {
      handle(e)
    }
  }
  function move(dest: string, hosts: string[]) {
    if (dest === '+') {
      open('create', hosts)
      return
    }
    edit({ action: 'move', hosts, key: dest })
  }
  function submit() {
    if (dialog === 'host') {
      const hosts = text
        .trim()
        .split(/[\s,，;；]+/)
        .filter(Boolean)
      if (
        hosts.some((host) =>
          data.domains.some(
            (d) => d.info.host === host.toLowerCase().replace(/\.$/, '') && d.info.group !== current.key,
          ),
        )
      ) {
        confirm(t('sources.moveTitle'), t('sources.moveBody'), t('sources.moveConfirm'), () =>
          edit({ action: 'move', key: current.key, hosts }),
        )
      } else edit({ action: 'move', key: current.key, hosts })
    } else if (dialog === 'create' || dialog === 'rename')
      edit({ action: dialog, key: current.key, name: text.trim(), hosts: hostList })
  }
  function setPolicy(n: number) {
    edit({ action: 'policy', key: current.key, policy: n })
  }
</script>

<div class="page-head">
  <h1>{t('nav.sources')}</h1>
  <div class="tools">
    {#if data.canUndo}<button class="link" onclick={() => edit({ action: 'undo' })}
        ><Undo2 />{t('sources.undo')}</button
      >{/if}
    <label class="searchbox"
      ><Search /><input
        type="search"
        aria-label={t('sources.search')}
        placeholder={t('sources.search')}
        bind:value={q}
        oninput={() => (selected = [])}
      /></label
    >
    <button
      class="primary"
      onclick={() => {
        q = ''
        open('create')
      }}><Plus />{t('sources.create')}</button
    >
  </div>
</div>
{#if current}
  <div class="columns">
    <div class="left">
      <div class="group label">
        <span>{t('sources.group')}</span><span>{t('sources.videos')}</span><span
          >{t('sources.size')}</span
        ><span>{t('common.policy')}</span>
      </div>
      {#each visible as g (g.key)}
        {@const list = members(g)}
        {@const info = sum(list)}
        <div class:pending={g.key === 'pending'}>
          <button class="group entry" aria-pressed={current.key === g.key} onclick={() => choose(g.key)}>
            <span class="row"
              ><Folder /><span class="grow"
                ><b class="ell">{groupName(g.key, g.name)}</b><small
                  >{t('common.domains', { count: list.length })}</small
                ></span
              ></span
            >
            <span>{info.count}</span><span>{bytes(info.bytes)}</span><span>{policy(g.policy)}</span>
          </button>
        </div>
      {/each}
    </div>
    <div class="right">
      <GroupFolder
        {current}
        empty={!members(current).length}
        {stats}
        rename={() => open('rename')}
        {edit}
      />

      <div class="policy">
        <h3>{current.key === 'pending' ? t('sources.default') : t('sources.retention')}</h3>
        <div class="segment sliding" use:indicator>
          {#each [[0, t('policy.keep')], [24, t('policy.temp')], [-1, t('policy.record')]] as entry}
            {@const p = Number(entry[0])}
            <button
              aria-pressed={p === 24 ? current.policy > 0 : current.policy === p}
              onclick={() => setPolicy(p === 24 && current.policy > 0 ? current.policy : p)}
              >{entry[1]}</button
            >
          {/each}
        </div>
        {#if current.policy > 0}<div class="spread ttl">
            <span class="sub">{t('sources.since')}</span><Select
              label={t('sources.ttl')}
              options={rules().slice(1)}
              value={String(current.policy)}
              change={(v) => setPolicy(+v)}
              small
            />
          </div>{/if}
        <small>{current.policy === -1 ? t('sources.recordHint') : t('sources.ruleHint')}</small>
      </div>
      {#if ui.summary}
        {@const prefs = ui.summary.prefs}
        {@const limits = current.download ?? prefs}
        <div class="policy spread downloads">
          <div>
            <h3>{t('download.group')}</h3>
            <small>
              {current.download ? '' : t('download.inherited') + ' · '}
              {t('download.summary', {
                jobs: Math.min(limits.jobs, prefs.jobs),
                threads: limits.threads,
              })}
            </small>
          </div>
          <button type="button" class="link" onclick={() => open('download')}>
            {t('download.edit')}
          </button>
        </div>
      {/if}
      <DomainList
        {current}
        {rows}
        bind:selected
        {destinations}
        count={stats.count}
        add={() => open('host')}
        {move}
        {edit}
      />
    </div>
  </div>
{:else}
  <div class="empty">
    <Folder />
    <h3>{t('sources.none')}</h3>
    <button class="link" onclick={() => (q = '')}>{t('common.clearSearch')}</button>
  </div>
{/if}
{#if dialog === 'download' && current && ui.summary}
  <GroupDownloadDialog group={current} prefs={ui.summary.prefs} close={() => (dialog = '')} {edit} />
{:else if dialog}
  <Modal
    title={dialog === 'create'
      ? t('sources.create')
      : dialog === 'rename'
        ? t('sources.rename')
        : t('sources.addDomain')}
    close={() => (dialog = '')}
  >
    <form
      onsubmit={(e) => {
        e.preventDefault()
        submit()
      }}
    >
      <label class="field"
        >{dialog === 'host' ? t('sources.domain') : t('sources.name')}
        {#if dialog === 'host'}<textarea
            rows="4"
            bind:value={text}
            placeholder={t('sources.domainHint')}
            required
          ></textarea>
        {:else}<input
            bind:value={text}
            required
            maxlength="40"
            placeholder={t('sources.nameHint')}
          />{/if}
      </label>
      {#if dialog === 'create'}<p class="sub helper">
          {hostList.length ? t('sources.moveAlso', { count: hostList.length }) : ''}
          {t('sources.createHint')}
        </p>{/if}
      <div class="modal-actions">
        <button type="button" class="soft" onclick={() => (dialog = '')}>{t('common.cancel')}</button
        ><button class="primary" disabled={!text.trim()}>{t('common.confirm')}</button>
      </div>
    </form>
  </Modal>
{/if}

<style>
  .columns {
    display: grid;
    grid-template-columns: 1.28fr 1fr;
    border-top: 1px solid var(--line);
    min-height: calc(100vh - 230px);
  }
  .left {
    min-width: 0;
    padding: 16px clamp(20px, 3vw, 49px) 25px 0;
  }
  .right {
    border-left: 1px solid var(--line);
    padding: 38px 0 0 clamp(20px, 3.1vw, 52px);
    min-width: 0;
  }
  .group {
    display: grid;
    width: 100%;
    grid-template-columns: minmax(0, 1.55fr) 0.55fr 0.84fr 0.9fr;
    text-align: right;
    align-items: center;
    padding: 0 15px;
    gap: 7px;
  }
  .group > span:first-child {
    text-align: left;
  }
  .label {
    font-size: 13px;
    color: var(--sub);
    height: 44px;
  }
  .entry {
    border-bottom: 1px solid var(--line);
    border-radius: 0;
    height: 80px;
    transition:
      background-color var(--row-hover),
      border-radius var(--row-hover),
      color var(--row-hover),
      border-color var(--row-hover),
      transform 150ms;
  }
  .entry:is(:hover, :focus-visible) {
    background: var(--wash);
    border-radius: 11px;
  }
  .entry[aria-pressed='true'] {
    color: var(--blue);
    background: var(--pale);
    border-color: transparent;
    border-radius: 11px;
  }
  .entry > span:first-child {
    min-width: 0;
    gap: 14px;
  }
  .entry :global(svg.lucide) {
    height: 27px;
    width: 27px;
    fill: var(--paper-tab);
    color: var(--folder-ink);
    stroke-width: 1.4;
    transition:
      color var(--row-hover),
      fill var(--row-hover);
  }
  .entry[aria-pressed='true'] :global(svg) {
    color: var(--blue);
    fill: var(--sky);
  }
  .pending {
    padding-bottom: 10px;
    border-bottom: 1px solid var(--edge-line);
    margin-bottom: 9px;
  }
  .pending .entry {
    border: 0;
  }
  .pending .entry :global(svg) {
    color: var(--pending);
    fill: var(--warm);
  }
  b.ell {
    display: block;
    font-size: 15px;
  }
  .group small {
    display: block;
    font-size: 12px;
    margin-top: 3px;
  }
  .policy {
    padding: 21px 0;
    border-bottom: 1px solid var(--line);
  }
  .policy:last-child {
    border: 0;
  }
  .downloads small {
    display: block;
    margin-top: 5px;
  }
  .segment {
    margin: 12px 0;
  }
  .ttl {
    margin-bottom: 8px;
  }
  .helper {
    margin-top: 12px;
  }
  @media (max-width: 1050px) {
    .columns {
      grid-template-columns: 1.15fr 1fr;
    }
    .group {
      padding: 0 9px;
      font-size: 13px;
    }
    .entry > span:first-child {
      gap: 7px;
    }
    .group b.ell {
      font-size: 14px;
    }
  }
  @media (max-width: 820px) {
    .columns {
      display: block;
    }
    .right {
      border-left: 0;
      padding-left: 0;
    }
    .left {
      padding-right: 0;
    }
  }
</style>
