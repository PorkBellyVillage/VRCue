<script lang="ts">
  import { t } from '../../i18n/index.svelte'
  import { Copy, ListFilter, FileText } from '@lucide/svelte'
  import { initialRows } from '../../lib/initial-rows.svelte'
  import { time } from '../../lib/format'
  import type { LogPage } from '../../lib/types'
  let {
    log,
    ids,
    all,
    active,
    choose,
    choosePage,
    copy,
  }: {
    log: LogPage
    ids: string[]
    all: boolean
    active: boolean
    choose: (id: string) => void
    choosePage: () => void
    copy: (id: string) => void
  } = $props()
  const rows = initialRows(() => log.rows, 48)
</script>

<div class="lineup table-label">
  <input
    aria-label={t('logs.selectPage')}
    type="checkbox"
    checked={all}
    indeterminate={!all && log.rows.some((row) => ids.includes(row.id))}
    disabled={!log.rows.length}
    onchange={choosePage}
  />
  <span>{t('logs.time')}</span><span>{t('logs.levelColumn')}</span><span>{t('logs.areaColumn')}</span
  ><span>{t('logs.message')}</span><span></span>
</div>
{#each rows.visible as item (item.id)}
  <div class="lineup entry" class:selected={ids.includes(item.id)}>
    <input
      type="checkbox"
      aria-label={t('logs.choose', { id: item.id })}
      checked={ids.includes(item.id)}
      onchange={() => choose(item.id)}
    />
    <time>{time(item.ts, true)}</time>
    <span class="level" class:warning={item.level === 'WARN'} class:critical={item.level === 'ERROR'}
      >{t(`logs.${item.level}`)}</span
    >
    <span class="area">{item.area}</span>
    <span class="break msg">{item.message}</span>
    <button class="icon" title={t('logs.copy')} aria-label={t('logs.copy')} onclick={() => copy(item.id)}
      ><Copy /></button
    >
  </div>
{:else}
  <div class="empty">
    {#if active}<ListFilter />
      <h3>{t('logs.none')}</h3>
      <p>{t('logs.retry')}</p>{:else}<FileText />
      <h3>{t('logs.empty')}</h3>
      <p>{t('logs.emptyHint')}</p>{/if}
  </div>
{/each}
{#if rows.space}<div aria-hidden="true" style:height={rows.space + 'px'}></div>{/if}

<style>
  .lineup {
    display: grid;
    align-items: center;
    grid-template-columns: 28px 173px 82px 85px minmax(0, 1fr) 32px;
    padding: 0 12px;
    gap: 6px;
  }
  .entry {
    border-bottom: 1px solid var(--line);
    transition: background-color var(--row-hover);
    min-height: 48px;
    padding-block: 6px;
    font-size: 13px;
  }
  .entry:is(:hover, :focus-within) {
    background: var(--surface-hover);
  }
  .entry.selected {
    background: var(--pale);
  }
  time {
    font:
      12px 'Cascadia Mono',
      Consolas,
      monospace;
    color: var(--sub);
    letter-spacing: -0.25px;
  }
  .level {
    font-size: 12px;
    font-weight: 600;
    border-radius: 4px;
    justify-self: start;
    padding: 2px 8px;
    color: var(--blue);
    background: var(--pale);
  }
  .level.warning {
    color: var(--pending);
    background: var(--warm);
  }
  .level.critical {
    color: var(--danger);
    background: color-mix(in srgb, var(--danger) 11%, var(--paper));
  }
  .msg {
    line-height: 1.75;
    user-select: text;
    white-space: pre-wrap;
  }
  .area {
    color: var(--sub);
    font-weight: 550;
  }
  @media (max-width: 980px) {
    .lineup {
      grid-template-columns: 22px 153px 75px 74px minmax(0, 1fr) 32px;
    }
  }
  @media (max-width: 700px) {
    .lineup {
      grid-template-columns: 20px 145px 51px auto 28px;
    }
    .table-label span:nth-of-type(4) {
      display: none;
    }
    .entry .msg {
      grid-column: 2/5;
      grid-row: 2;
    }
    .entry .icon {
      grid-column: 5;
      grid-row: 1;
    }
  }
</style>
