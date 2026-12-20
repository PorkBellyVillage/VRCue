<script lang="ts">
  import { t } from '../i18n/index.svelte'
  import { ChevronLeft, ChevronRight } from '@lucide/svelte'
  let {
    offset,
    total,
    size = 50,
    change,
  }: { offset: number; total: number; size?: number; change: (v: number) => void } = $props()
</script>

{#if total > size}
  <div class="row pager">
    {t('pager.range', { start: offset + 1, end: Math.min(total, offset + size), total })}
    <button
      class="icon"
      aria-label={t('pager.previous')}
      disabled={!offset}
      onclick={() => change(Math.max(0, offset - size))}><ChevronLeft /></button
    >
    <button
      class="icon"
      aria-label={t('pager.next')}
      disabled={offset + size >= total}
      onclick={() => change(offset + size)}><ChevronRight /></button
    >
  </div>
{/if}

<style>
  .pager {
    justify-content: flex-end;
    padding: 14px 0;
    color: var(--sub);
    font-size: 13px;
  }
</style>
