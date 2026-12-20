<script lang="ts">
  import { t, groupName } from '../../i18n/index.svelte'
  import { FolderOpen, Pencil, Trash2 } from '@lucide/svelte'
  import { api } from '../../lib/api'
  import { confirm, handle } from '../../lib/state.svelte'
  import { bytes, total, buckets } from '../../lib/format'
  import type { Group, GroupChange } from '../../lib/types'
  let {
    current,
    empty,
    stats,
    rename,
    edit,
  }: {
    current: Group
    empty: boolean
    stats: { sizes: number[]; counts: number[]; bytes: number; count: number }
    rename: () => void
    edit: (change: GroupChange) => Promise<void>
  } = $props()
</script>

{#key current.key}
  <div class="folder">
    <div class="spread">
      <div class="row grow">
        <h2 class="ell">{groupName(current.key, current.name)}</h2>
        {#if current.key !== 'pending'}
          <button
            class="icon"
            title={t('folder.rename')}
            aria-label={t('sources.rename')}
            onclick={rename}><Pencil /></button
          >
          {#if empty}<button
              class="icon"
              title={t('folder.remove')}
              aria-label={t('folder.remove')}
              onclick={() =>
                confirm(t('folder.removeTitle'), t('folder.removeHint'), t('folder.delete'), () =>
                  edit({ action: 'delete', key: current.key }),
                )}><Trash2 /></button
            >{/if}
        {/if}
      </div>
      <button
        class="icon"
        title={t('folder.open')}
        aria-label={t('folder.open')}
        onclick={() => api.folder('group', current.key).catch(handle)}><FolderOpen /></button
      >
    </div>
    <div class="spread figure">
      <div>
        <strong>{bytes(stats.bytes)}</strong> <small>{t('common.videos', { count: stats.count })}</small>
      </div>
      <div class="blocks" aria-hidden="true">
        {#each Array(48) as _, i}
          {@const at = stats.sizes.findIndex(
            (v, j) => v > 0 && total(stats.sizes.slice(0, j + 1)) > ((i + 0.5) * stats.bytes) / 48,
          )}
          <i class={'b' + at}></i>
        {/each}
      </div>
    </div>
    <div class="legend">
      {#each buckets() as label, i}
        {#if stats.counts[i] || (!stats.count && i === 0)}<span
            ><i class={'legend-dot b' + i}></i>{label}
            {t('folder.detail', { size: bytes(stats.sizes[i]), count: stats.counts[i] })}</span
          >{/if}
      {/each}
    </div>
  </div>
{/key}

<style>
  @keyframes folder-enter {
    from {
      opacity: 0.72;
      transform: translateY(3px);
    }
  }
  @keyframes reveal-data {
    from {
      clip-path: inset(0 100% 0 0);
    }
    to {
      clip-path: inset(0);
    }
  }
  .folder {
    animation: folder-enter 230ms var(--ease) backwards;
    background: var(--folder);
    border: 1px solid var(--line);
    border-radius: 0 13px 13px 13px;
    padding: 13px 19px 15px;
    position: relative;
  }
  .folder:before {
    content: '';
    position: absolute;
    top: -11px;
    left: -1px;
    width: 39%;
    height: 11px;
    background: var(--paper-tab);
    clip-path: polygon(0 100%, 0 0, 85% 0, 100% 100%);
    border-radius: 9px 0 0;
  }
  .figure {
    min-height: 52px;
    margin: 6px 0;
    flex-wrap: wrap;
  }
  .figure small {
    margin-inline-start: 5px;
  }
  .figure strong {
    font-size: 26px;
    letter-spacing: -0.04em;
  }
  .blocks {
    animation: reveal-data 450ms var(--ease) backwards;
    display: grid;
    grid-template-columns: repeat(12, 1fr);
    gap: 3px;
  }
  i {
    display: block;
    width: 9px;
    height: 9px;
    border-radius: 2px;
  }
  .b-1 {
    background: var(--paper-tab);
  }
  .legend {
    display: flex;
    gap: 8px 16px;
    flex-wrap: wrap;
    font-size: 12px;
    color: var(--sub);
    border-top: 1px solid var(--line);
    padding-top: 12px;
  }
  .legend span {
    display: flex;
    align-items: center;
  }
  @media (max-width: 1050px) {
    .blocks i {
      width: 7px;
      height: 7px;
    }
  }
</style>
