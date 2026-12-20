<script lang="ts">
  import { t } from '../../i18n/index.svelte'
  import { HardDrive, Trash2, Plus, Play, Pause } from '@lucide/svelte'
  import { api } from '../../lib/api'
  import { bytes, total, buckets } from '../../lib/format'
  import { ui, confirm, handle, run, go, toast } from '../../lib/state.svelte'
  import type { Snapshot } from '../../lib/types'
  import LibraryTable from '../library/LibraryTable.svelte'
  import SpeedPlot from './SpeedPlot.svelte'
  let { s }: { s: Snapshot } = $props()
  let used = $derived(total(s.bytes))
  async function clean() {
    try {
      const [count, size] = await api.clean(true)
      if (!count) {
        toast(t('overview.noExpired'))
        return
      }
      confirm(
        t('overview.cleanTitle'),
        t('overview.cleanBody', { size: bytes(size), videos: t('common.videos', { count }) }),
        t('overview.cleanConfirm'),
        async () => {
          await run(async () => {
            const [n, b] = await api.clean(false)
            toast(t('overview.cleaned', { videos: t('common.videos', { count: n }), size: bytes(b) }))
          })
        },
      )
    } catch (e) {
      handle(e)
    }
  }
</script>

<section class="summary">
  <div class="hits">
    <div>
      <b title={t('overview.ratioHint')}>{t('overview.ratio')}</b>
      <div class="metric">
        {s.requests ? ((s.hits / s.requests) * 100).toFixed(1) : '—'}{#if s.requests}<span>%</span>{/if}
      </div>
    </div>
    <div class="sub">
      {t('overview.hits')} <strong>{s.hits}</strong><br />{t('overview.requests')}
      <strong>{s.requests}</strong>
    </div>
  </div>
  <div class="disk">
    <div class="spread">
      <b class="row"><HardDrive />{t('overview.used')}</b>
      <span><strong>{bytes(used)}</strong> <small>/ {s.prefs.quotaGb} GB</small></span>
    </div>
    <div class="scale">
      {#each s.bytes as n, i}{#if n}<i
            class={'b' + i}
            style:width={(n / Math.max(used, s.prefs.quotaGb * 1e9)) * 100 + '%'}
          ></i>{/if}{/each}
    </div>
    <div class="legend">
      {#each buckets() as label, i}
        <button
          onclick={() => go('cache', '', ['keep', 'temp', 'expired', 'partial'][i])}
          title={t('common.videos', { count: s.counts[i] })}
        >
          <i class={'legend-dot b' + i}></i>{label}
          {bytes(s.bytes[i])}
        </button>
      {/each}
    </div>
  </div>
  <button class="soft" onclick={clean}
    ><Trash2 />{t('overview.clean')}{#if s.bytes[2]}
      · {bytes(s.bytes[2])}{/if}</button
  >
</section>
<SpeedPlot {s} />
<div class="spread tasks">
  <div class="title-line">
    <h2>{t('overview.tasks')}</h2>
    <span class="count">{t('overview.active', { count: s.active })}</span>
    {#if s.failed}<button class="error" onclick={() => go('cache', '', 'failed')}
        >{t('overview.failed', { count: s.failed })}</button
      >{/if}
  </div>
  <div class="tools">
    <button class="soft" disabled={!s.prefs.preload} onclick={() => run(() => api.pause(!s.paused))}>
      {#if s.paused}<Play />{t('overview.resume')}{:else}<Pause />{t('overview.pause')}{/if}
    </button>
    <button class="primary" onclick={() => (ui.add = true)}><Plus />{t('library.add')}</button>
  </div>
</div>
<LibraryTable query={{ taskList: true }} />

<style>
  .summary {
    display: flex;
    align-items: center;
    gap: clamp(22px, 3vw, 60px);
    padding: 24px 0;
    border-bottom: 1px solid var(--line);
  }
  .summary b {
    font-size: 13px;
    font-weight: 550;
    color: var(--sub);
  }
  .hits {
    display: flex;
    align-items: center;
    gap: 20px;
    white-space: nowrap;
  }
  .sub {
    line-height: 1.85;
  }
  .sub strong {
    color: var(--ink);
  }
  .metric {
    font-size: clamp(39px, 3.8vw, 56px);
    font-weight: 600;
    letter-spacing: -0.045em;
    line-height: 1.14;
    margin-top: 3px;
  }
  .metric span {
    font-size: 0.64em;
    margin-left: 4px;
  }
  .disk {
    flex: 1;
    min-width: 0;
    border-left: 1px solid var(--line);
    padding-left: clamp(22px, 3vw, 56px);
  }
  .disk strong {
    font-size: 17px;
  }
  .disk :global(svg.lucide) {
    color: var(--blue);
  }
  .scale {
    display: flex;
    gap: 2px;
    overflow: hidden;
    height: 12px;
    background: var(--track);
    border-radius: 4px;
    margin: 13px 0;
  }
  .scale i {
    min-width: 3px;
    transform-origin: left;
    animation: cache-fill 660ms var(--ease) backwards;
    transition: width 460ms var(--ease);
  }
  @keyframes cache-fill {
    from {
      transform: scaleX(0);
    }
  }
  .legend {
    display: flex;
    flex-wrap: wrap;
    gap: 5px 16px;
  }
  .legend button {
    font-size: 12px;
    gap: 1px;
    color: var(--sub);
  }
  .tasks {
    margin: 22px 0 13px;
    flex-wrap: wrap;
  }
  .tasks .error {
    font-size: 13px;
  }
  @media (max-width: 1020px) {
    .summary {
      gap: 18px;
    }
    .disk {
      padding-left: 18px;
    }
    .hits {
      gap: 12px;
    }
    .summary .soft {
      padding: 0 10px;
    }
  }
  @media (max-width: 780px) {
    .summary {
      display: grid;
      grid-template-columns: 1fr auto;
    }
    .disk {
      grid-column: 1/-1;
      grid-row: 2;
      border: 0;
      padding: 0;
    }
    .hits {
      justify-content: space-between;
    }
    .legend {
      gap: 8px;
    }
  }
</style>
