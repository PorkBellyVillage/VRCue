<script lang="ts">
  import { t } from '../../i18n/index.svelte'
</script>

<!-- Keep the native placeholders in place while the first cache read finishes. -->
<div class="skeleton" role="status">
  <div class="totals" aria-hidden="true">
    <div><i></i><i></i></div>
    <div><i></i><i></i><i></i></div>
    <i></i>
  </div>
  <div class="spread chart-title" aria-hidden="true"><i></i><i></i></div>
  <div class="chart">{t('service.load')}</div>
  <div class="spread tasks" aria-hidden="true"><i></i><i></i></div>
  {#each [28, 22, 32, 24] as width}
    <div class="entry" aria-hidden="true">
      <i></i><i style:width={width * 2 + '%'}></i><i></i><i></i>
    </div>
  {/each}
</div>

<style>
  .skeleton {
    height: 100%;
    overflow: hidden;
  }
  i {
    display: block;
    background: var(--line);
    height: 13px;
    border-radius: 6px;
  }
  .totals {
    display: grid;
    align-items: center;
    grid-template-columns: 182px 1fr 126px;
    gap: 36px;
    height: 126px;
    border-bottom: 1px solid var(--line);
  }
  .totals div {
    display: grid;
    gap: 14px;
  }
  .totals div:first-child i:first-child {
    width: 84px;
  }
  .totals div:first-child i:last-child {
    width: 132px;
    height: 34px;
  }
  .totals div:nth-child(2) i:first-child {
    width: 116px;
  }
  .totals div:nth-child(2) i:last-child {
    width: 60%;
    height: 10px;
  }
  .totals > i,
  .spread i:last-child {
    height: 39px;
  }
  .chart-title {
    height: 69px;
  }
  .spread i:first-child {
    width: 212px;
    height: 18px;
  }
  .spread i:last-child {
    width: 188px;
  }
  .chart {
    display: grid;
    place-items: center;
    height: clamp(145px, 22vh, 255px);
    background: var(--soft);
    border-radius: 6px;
    color: var(--sub);
    font-size: 13px;
  }
  .tasks {
    margin: 47px 0 20px;
  }
  .tasks i:first-child {
    width: 148px;
  }
  .tasks i:last-child {
    width: 222px;
  }
  .entry {
    display: grid;
    align-items: center;
    height: 53px;
    grid-template-columns: 60px 1fr 40% 107px;
  }
  .entry i:first-child {
    height: 30px;
    width: 42px;
  }
  .entry i:nth-child(3) {
    width: 94px;
  }
</style>
