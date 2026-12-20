<script lang="ts">
  import { t } from '../../i18n/index.svelte'
  import { slide } from 'svelte/transition'
  import { reduceMotion } from '../../lib/motion'
  import { SvelteSet } from 'svelte/reactivity'
  import { Plus, Download, ArrowRight, ChevronRight } from '@lucide/svelte'
  import { api } from '../../lib/api'
  import { go, handle, refresh, toast } from '../../lib/state.svelte'
  import { bytes, total, time, policy, rules } from '../../lib/format'
  import type { Group, Domain, Choice, GroupChange } from '../../lib/types'
  import Select from '../../components/Select.svelte'

  let {
    current,
    rows,
    selected = $bindable(),
    destinations,
    count,
    add,
    move,
    edit,
  }: {
    current: Group
    rows: Domain[]
    selected: string[]
    destinations: Choice[]
    count: number
    add: () => void
    move: (dest: string, hosts: string[]) => void
    edit: (change: GroupChange) => Promise<void>
  } = $props()
  const policyOptions = $derived([
    { value: 'inherit', label: t('domain.inherit') },
    ...rules(),
    { value: '-1', label: t('policy.record') },
  ])
  const expanded = new SvelteSet<string>()
  function toggle(host: string) {
    selected = selected.includes(host) ? selected.filter((v) => v !== host) : [...selected, host]
  }
</script>

<div class="domains">
  <div class="spread">
    <div class="title-line">
      <h3>{current.key === 'pending' ? t('domain.unassigned') : t('domain.title')}</h3>
      <span class="count">{rows.length}</span>
    </div>
    <button class="link" onclick={add}><Plus />{t('sources.addDomain')}</button>
  </div>
  {#if rows.length}
    <div class="spread selection" class:picking={selected.length}>
      <label class="row"
        ><input
          aria-label={t('domain.all')}
          type="checkbox"
          checked={selected.length === rows.length}
          indeterminate={selected.length > 0 && selected.length < rows.length}
          onchange={() =>
            (selected = selected.length === rows.length ? [] : rows.map((d) => d.info.host))}
        />{selected.length
          ? t('common.selection', { selected: selected.length, total: rows.length })
          : t('common.selectAll')}</label
      >
      {#if selected.length}<div class="row batch">
          <Select
            label={t('domain.bulkRule')}
            value=""
            placeholder={t('common.policy')}
            options={policyOptions}
            change={(v) =>
              edit({
                action: 'domainPolicy',
                hosts: selected,
                policy: v === 'inherit' ? null : +v,
              })}
            small
          />
          <Select
            label={t('domain.bulkMove')}
            value=""
            placeholder={t('domain.bulkTo')}
            options={destinations}
            change={(v) => move(v, selected)}
            small
          />
        </div>{/if}
    </div>
    {#each rows as d (d.info.host)}
      <div class="domain">
        <div class="row">
          <input
            aria-label={t('domain.select', { host: d.info.host })}
            type="checkbox"
            checked={selected.includes(d.info.host)}
            onchange={() => toggle(d.info.host)}
          />
          <div class="grow">
            <b class="ell" title={d.info.host}>{d.info.host}</b>
            <small title={t('domain.last', { date: time(d.info.last) })}
              >{t('common.videos', { count: total(d.counts) })} · {bytes(total(d.bytes))}{d.info.seen
                ? ' · ' + t('domain.seen', { count: d.info.seen })
                : ''}</small
            >
          </div>
          {#if d.recent}<button
              class="icon"
              title={t('domain.cache')}
              aria-label={t('domain.cache')}
              onclick={async () => {
                try {
                  await api.recent(d.info.host)
                  toast(t('domain.submitted'))
                  await refresh()
                } catch (e) {
                  handle(e)
                }
              }}><Download /></button
            >{/if}
          <Select
            label={t('domain.move', { host: d.info.host })}
            value=""
            placeholder={t('domain.to')}
            options={destinations}
            change={(v) => move(v, [d.info.host])}
            small
          />
        </div>
        <div class="details">
          <button
            class="disclosure"
            aria-expanded={expanded.has(d.info.host)}
            onclick={() =>
              expanded.has(d.info.host) ? expanded.delete(d.info.host) : expanded.add(d.info.host)}
          >
            <ChevronRight />{d.info.policy === null
              ? t('domain.inherit')
              : t('domain.custom', { policy: policy(d.info.policy) })}</button
          >
          {#if expanded.has(d.info.host)}
            <div class="spread" transition:slide={{ duration: reduceMotion() ? 0 : 210 }}>
              <small>{t('domain.first', { date: time(d.info.first) })}</small><Select
                label={t('domain.rule')}
                value={String(d.info.policy ?? 'inherit')}
                options={policyOptions}
                change={(v) =>
                  edit({
                    action: 'domainPolicy',
                    hosts: [d.info.host],
                    policy: v === 'inherit' ? null : +v,
                  })}
                small
              />
            </div>
          {/if}
        </div>
      </div>
    {/each}
  {:else}
    <div class="empty">
      <p>
        {current.key === 'pending' ? t('domain.new') : t('domain.empty')}
      </p>
    </div>
  {/if}
  {#if count}<button class="link reveal" onclick={() => go('cache', current.key)}
      >{t('domain.show', { count })}<ArrowRight /></button
    >{/if}
</div>

<style>
  .batch {
    flex-wrap: wrap;
    animation: appear 0.24s var(--ease);
    gap: 7px;
  }
  .selection {
    flex-wrap: wrap;
    row-gap: 7px;
  }
  b.ell {
    display: block;
    font-size: 15px;
  }
  .domain small {
    display: block;
    font-size: 12px;
    margin-top: 3px;
  }
  .domains {
    padding: 21px 0;
    border-bottom: 1px solid var(--line);
  }
  .domains:last-child {
    border: 0;
  }
  .selection {
    margin-top: 11px;
    margin-inline: -7px;
    padding: 5px 7px;
    transition:
      background-color 0.19s,
      border-color 0.19s;
    min-height: 43px;
    font-size: 13px;
    color: var(--sub);
    border-bottom: 1px solid var(--line);
  }
  .selection.picking {
    background: var(--pale);
    border-color: transparent;
    border-radius: 7px;
  }
  .domain:is(:hover, :focus-within) {
    background-color: var(--surface-hover);
  }
  .domain:has(input:checked) {
    background: var(--wash);
  }
  .domain {
    margin-inline: -7px;
    border-radius: 6px;
    transition: background-color var(--row-hover);
    padding: 12px 7px 10px;
    border-bottom: 1px solid var(--line);
  }
  .domain b.ell {
    font-size: 14px;
  }
  .domain .row,
  .domain .grow {
    min-width: 0;
  }
  .reveal {
    margin-top: 16px;
  }
  .details {
    margin-left: 25px;
    padding-top: 3px;
  }
  .disclosure :global(svg.lucide) {
    width: 13px;
    height: 13px;
    transition: transform 210ms var(--ease);
  }
  .disclosure[aria-expanded='true'] :global(svg) {
    transform: rotate(90deg);
  }
  .disclosure {
    gap: 2px;
    cursor: pointer;
    color: var(--muted);
    font-size: 12px;
  }
  .details .spread {
    margin-top: 5px;
  }
</style>
