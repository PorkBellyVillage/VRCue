<script lang="ts">
  import { Cable, HardDrive, Globe } from '@lucide/svelte'
  import { t } from '../../i18n/index.svelte'
  import { api } from '../../lib/api'
  import { go, handle, refresh, ui } from '../../lib/state.svelte'
  import { resolverError } from '../../lib/resolver.svelte'
  import type { Snapshot } from '../../lib/types'
  import Modal from '../../components/Modal.svelte'
  let { s }: { s: Snapshot } = $props()
  let busy = $state(false)

  async function finish(configure: boolean) {
    if (busy) return
    busy = true
    try {
      let review = false
      if (configure) {
        const r = await api.connectionReport()
        // The native watcher owns the deferred swap, even after this window closes.
        review =
          r.blocker === 'unavailable' ||
          (!r.audit.verified && r.audit.state !== 'missing') ||
          r.otherInstall ||
          r.needsApproval ||
          r.updating ||
          r.hosts === 'conflict' ||
          r.hosts === 'unavailable'
      }
      try {
        await api.finishWelcome(review ? null : configure)
      } catch (error) {
        if (!configure) throw error
        resolverError(error)
        await api.finishWelcome(null)
        review = true
      }
      if (review) {
        const problem = ui.notice?.error ? ui.notice : null
        go('diagnostics')
        if (problem) ui.notice = problem
      }
      await refresh()
    } catch (e) {
      handle(e)
    } finally {
      busy = false
    }
  }
</script>

<Modal title={t('welcome.title')} width={540} close={() => finish(false)}>
  <div class="steps">
    <div>
      <Cable />
      <section>
        <strong>{t('welcome.bridge')}</strong>
        <p>{t('welcome.bridgeHint')}</p>
      </section>
    </div>
    <div>
      <Globe />
      <section>
        <strong>{t('welcome.network')}</strong>
        <p>{t('welcome.networkHint')}</p>
      </section>
    </div>
    <div>
      <HardDrive />
      <section>
        <strong>{t('welcome.storage', { size: s.prefs.quotaGb })}</strong>
        <p>{t('welcome.storageHint')}</p>
      </section>
    </div>
  </div>
  <div class="modal-actions">
    <button class="soft" disabled={busy} onclick={() => finish(false)}>{t('welcome.skip')}</button>
    <button class="primary" disabled={busy} onclick={() => finish(true)}
      >{t(busy ? 'bridge.checking' : 'welcome.start')}</button
    >
  </div>
</Modal>

<style>
  .steps > div {
    display: flex;
    gap: 14px;
    padding-block: 14px;
  }
  .steps > div:first-child {
    padding-top: 0;
  }
  .steps > div + div {
    border-top: 1px solid var(--line);
  }
  .steps :global(svg) {
    margin-top: 2px;
    color: var(--blue);
  }
  p {
    margin: 5px 0 0;
    color: var(--sub);
    font-size: 13px;
    line-height: 1.6;
  }
</style>
