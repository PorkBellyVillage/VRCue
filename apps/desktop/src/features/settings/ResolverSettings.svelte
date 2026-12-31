<script lang="ts">
  import { onMount } from 'svelte'
  import { RefreshCw, ShieldCheck, ShieldAlert, Shield, Radio } from '@lucide/svelte'
  import { t } from '../../i18n/index.svelte'
  import { health } from '../../lib/diagnostics.svelte'
  import {
    resolver,
    inspectResolver as check,
    changeResolver,
    stateLabels,
  } from '../../lib/resolver.svelte'
  import { api } from '../../lib/api'
  import { confirm, go } from '../../lib/state.svelte'
  const info = $derived(resolver.info)
  const working = $derived(resolver.working)
  const checked = $derived(info?.verified === true)
  const active = $derived(checked && info?.state === 'active')
  const disconnected = $derived(info?.state === 'disconnected')
  const repair = $derived(info?.state === 'repair')
  const label = $derived(repair ? t('bridge.update') : t('bridge.install'))

  const blocker = $derived(resolver.failed ? null : resolver.report?.blocker)
  onMount(() => {
    if (!working) void check()
  })

  async function change(enable: boolean) {
    // Refresh immediately before a change, even between global process polls.
    if (await api.bridgeBlocker().catch(() => 'unavailable')) {
      void check()
      return
    }
    if (enable) {
      go('diagnostics', '', 'connect')
      return
    }
    const action = t('bridge.restore')
    confirm(action, t('bridge.restoreHint'), action, async () => {
      await changeResolver(false)
    })
  }
</script>

<div class="resolver" aria-busy={working}>
  <div
    class="row heading"
    class:verified={active && health.result.level === 'ready'}
    class:original={info?.state === 'original'}
    class:warning={info && info.state !== 'original' && health.result.level === 'limited'}
    class:error={info && info.state !== 'original' && health.result.level === 'repair'}
  >
    {#if active}<Radio />{:else if info?.state === 'original'}<Shield
      />{:else if checked && !disconnected}<ShieldCheck />{:else}<ShieldAlert />{/if}
    <b aria-live="polite">{info ? t(stateLabels[info.state]) : t('bridge.checking')}</b>
    <button class="link" type="button" onclick={() => go('diagnostics')}>{t('diagnosis.title')}</button>
    <button
      class="link"
      type="button"
      aria-label={t('bridge.check')}
      title={t('bridge.check')}
      disabled={working}
      onclick={check}><RefreshCw /></button
    >
  </div>
  {#if info}
    <small>
      {#if disconnected}
        {t('bridge.connectionHint')}
      {:else if active}
        {health.result.level === 'ready' ? t('bridge.offline') : health.summary}
      {:else if checked}
        {info.state === 'legacy' ? t('bridge.migrate') : t('bridge.ready')}
      {:else}
        {info.state === 'missing' ? t('bridge.firstRun') : t('bridge.unverified')}
      {/if}
    </small>
    {#if checked}
      {#if blocker && (blocker !== 'game' || health.result.rows.game)}<small
          class="blocker"
          role="status"
          >{t(
            blocker === 'game'
              ? 'bridge.gameRunning'
              : blocker === 'legacy'
                ? 'bridge.legacyRunning'
                : 'bridge.checkFailed',
          )}</small
        >{/if}
      <div class="row actions">
        <small
          >{t('bridge.verified')}{#if info.readOnly && (active || disconnected)}
            · {t('diagnosis.protected')}{/if}</small
        >
        {#if !active && !disconnected}
          <button
            type="button"
            class="link"
            disabled={working || blocker !== null}
            onclick={() => change(true)}>{label}</button
          >
        {/if}
        {#if active || disconnected || repair || info.state === 'legacy'}
          <button
            type="button"
            class="link"
            disabled={working || blocker !== null}
            onclick={() => change(false)}>{t('bridge.restore')}</button
          >
        {/if}
      </div>
    {/if}
  {/if}
</div>

<style>
  .resolver {
    padding: 13px 15px;
    margin-bottom: 15px;
    border: 1px solid var(--line);
    border-radius: 10px;
  }
  .heading,
  .actions {
    gap: 9px;
    flex-wrap: wrap;
    font-size: 13px;
  }
  .heading b,
  .actions small {
    margin-right: auto;
  }
  .heading :global(svg) {
    width: 17px;
    height: 17px;
  }
  .verified {
    color: var(--connected);
  }
  .original {
    color: var(--original);
  }
  .warning,
  .resolver .blocker {
    color: var(--attention);
  }
  .resolver .blocker {
    margin-top: 10px;
    font-weight: 550;
  }
  .actions button:disabled {
    opacity: 0.5;
    cursor: not-allowed;
  }
  .heading button {
    display: inline-flex;
    align-items: center;
    color: var(--sub);
  }
  .actions {
    margin-top: 7px;
  }
  .actions small {
    margin-top: 0;
  }
  .resolver[aria-busy='true'] .heading button :global(svg) {
    animation: verify 1s linear infinite;
  }
  @keyframes verify {
    to {
      transform: rotate(360deg);
    }
  }
</style>
