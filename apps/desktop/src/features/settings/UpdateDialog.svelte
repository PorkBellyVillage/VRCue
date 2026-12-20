<script lang="ts">
  import { Download, ExternalLink } from '@lucide/svelte'
  import { t } from '../../i18n/index.svelte'
  import { api } from '../../lib/api'
  import { bytes, percent } from '../../lib/format'
  import { handle, refresh } from '../../lib/state.svelte'
  import type { UpdateStatus } from '../../lib/types'
  import { updateError, updates } from '../../lib/update.svelte'
  import Modal from '../../components/Modal.svelte'

  let {
    status,
    release,
    current,
  }: {
    status: UpdateStatus
    release: NonNullable<UpdateStatus['package']>
    current: string
  } = $props()
  let starting = $state(false)
  let closing = $state(false)
  const busy = $derived(starting || status.phase !== 'idle')
  const progress = $derived(percent(status.downloaded, release.size))
  // Show the release text without interpreting remote HTML or loading images.
  const notes = $derived(
    release.notes
      .replace(/<!--[\s\S]*?-->/g, '')
      .replace(/^#{1,6}\s+/gm, '')
      .replace(/\*\*(.*?)\*\*/g, '$1')
      .trim(),
  )

  async function close() {
    if (busy || closing) return
    closing = true
    try {
      await api.dismissUpdate()
      await refresh()
      updates.open = false
    } catch (e) {
      handle(e)
    } finally {
      closing = false
    }
  }

  async function install() {
    if (busy || closing) return
    starting = true
    try {
      await api.installUpdate(release.version)
    } catch (issue) {
      updateError(issue)
    } finally {
      await refresh()
      starting = false
    }
  }
</script>

<Modal
  title={t('update.available', { version: release.version })}
  width={525}
  {close}
  locked={busy || closing}
>
  <div class="flow">
    <div class="spread">
      <span class="sub">v{current} → v{release.version} · {bytes(release.size)}</span>
      <button class="link" onclick={() => api.openRelease().catch(handle)}>
        {t('update.release')}
        <ExternalLink />
      </button>
    </div>
    {#if notes}<div class="notes">{notes}</div>{/if}
    {#if busy}
      {#if status.phase === 'preparing' || status.phase === 'restarting'}
        <p role="status">{t(status.phase === 'preparing' ? 'update.preparing' : 'update.restarting')}</p>
      {:else}
        <div>
          <div class="spread" role="status">
            <span>{t('update.downloading')} · {progress}%</span>
            <small>{bytes(status.downloaded)} / {bytes(release.size)}</small>
          </div>
          <progress aria-label={t('update.downloading')} max="100" value={progress}></progress>
        </div>
      {/if}
    {:else if status.issue}
      <p class="error" role="alert">{t(`update.${status.issue}`)}</p>
    {:else}
      <p class="modal-note">{t('update.restartHint')}</p>
    {/if}
  </div>
  <div class="modal-actions">
    {#if busy}
      <button
        class="soft"
        disabled={status.phase !== 'downloading'}
        onclick={() => api.cancelUpdate().catch(handle)}>{t('common.cancel')}</button
      >
    {:else}
      <button class="soft" disabled={closing} onclick={close}>{t('update.later')}</button>
      <button class="primary" disabled={closing} onclick={install}
        ><Download />{t('update.install')}</button
      >
    {/if}
  </div>
</Modal>

<style>
  .notes {
    max-height: min(32vh, 260px);
    padding: 14px 16px;
    background: var(--soft);
    border-radius: 10px;
    overflow: auto;
    scrollbar-width: thin;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    line-height: 1.7;
  }
  progress {
    display: block;
    margin-top: 10px;
    width: 100%;
    height: 8px;
    accent-color: var(--action);
  }
  .spread {
    gap: 12px;
    flex-wrap: wrap;
  }
</style>
