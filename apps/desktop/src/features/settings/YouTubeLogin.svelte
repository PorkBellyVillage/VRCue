<script lang="ts">
  import { t } from '../../i18n/index.svelte'
  import YouTubeImport from './YouTubeImport.svelte'
  import Modal from '../../components/Modal.svelte'
  import {
    KeyRound,
    CircleCheck,
    AppWindow,
    Puzzle,
    FileText,
    ChevronRight,
    AlertCircle,
  } from '@lucide/svelte'
  import { confirm, handle, refresh, toast } from '../../lib/state.svelte'
  import { api } from '../../lib/api'
  import type { Preferences, Snapshot } from '../../lib/types'
  import Toggle from '../../components/Toggle.svelte'
  import { time } from '../../lib/format'
  let { s, draft = $bindable() }: { s: Snapshot; draft: Preferences } = $props()
  let busy = $state(false)
  let mode = $state<'choose' | 'extension' | 'manual' | null>(null)
  let folder = $state('')
  const status = $derived(
    s.loginNeedsVerification
      ? t('login.needsVerification')
      : s.loginExtension
        ? t('login.extensionSaved')
        : s.loginWeb
          ? t('login.webSaved')
          : s.loggedIn
            ? t('login.saved')
            : t('login.anonymous'),
  )
  async function updated(remove = false) {
    await refresh()
    draft.youtubePlayback = false
    toast(remove ? t('login.removed') : t('login.added'))
  }
  async function openWindow(manage = false) {
    if (busy) return
    busy = true
    try {
      await api.openYouTubeWindow(manage)
      mode = null
    } catch (e) {
      handle(e)
    } finally {
      busy = false
    }
  }
  async function remove() {
    busy = true
    try {
      if (await api.login(true)) await updated(true)
    } catch (e) {
      handle(e)
    } finally {
      busy = false
    }
  }
  function manual() {
    mode = null
    if (s.loggedIn)
      confirm(t('login.renewTitle'), t('login.renewHint'), t('login.renew'), async () => {
        mode = 'manual'
      })
    else mode = 'manual'
  }
  async function install() {
    busy = true
    try {
      folder = await api.setupYouTubeExtension()
    } catch (e) {
      handle(e)
    } finally {
      busy = false
    }
  }
</script>

<section id="youtube-login">
  <h2 class="section-title"><KeyRound />{t('login.title')}</h2>
  <div class="spread">
    <div>
      <span
        class="login-status"
        class:warning={s.loginNeedsVerification}
        class:linked={s.loggedIn && !s.loginNeedsVerification}
      >
        {#if s.loginNeedsVerification}<AlertCircle size={16} />{:else if s.loggedIn}<CircleCheck
            size={16}
          />{/if}
        <span>{status}</span>
      </span>
      {#if s.loginRefreshed}<small>{t('login.verifiedAt', { time: time(s.loginRefreshed) })}</small>{/if}
    </div>
    <button class="primary" type="button" disabled={busy} onclick={() => (mode = 'choose')}
      >{t('login.choose')}</button
    >
  </div>
  {#if s.loggedIn}
    <div class="spread">
      <div>{t('login.enable')}<small>{t('login.enableHint')}</small></div>
      <Toggle
        label={t('login.enable')}
        value={draft.youtubePlayback}
        change={(v) => (draft.youtubePlayback = v)}
      />
    </div>
    <div class="account-actions">
      {#if s.loginWeb}<button type="button" class="link" disabled={busy} onclick={() => openWindow(true)}
          >{t('login.manage')}</button
        >{/if}
      <button
        type="button"
        class="link"
        disabled={busy}
        onclick={() => confirm(t('login.removeTitle'), t('login.removeHint'), t('login.remove'), remove)}
        >{t('login.remove')}</button
      >
    </div>
  {/if}
</section>

{#if mode === 'choose'}
  <Modal title={t('login.choose')} close={() => (mode = null)} width={500}>
    <div class="methods">
      <button type="button" onclick={() => (mode = 'extension')}
        ><Puzzle /><span><b>{t('login.extension')}</b><small>{t('login.extensionHint')}</small></span
        ><ChevronRight /></button
      >
      <button type="button" disabled={busy} onclick={() => openWindow()}
        ><AppWindow /><span><b>{t('login.web')}</b><small>{t('login.webHint')}</small></span
        ><ChevronRight /></button
      >
      <button type="button" onclick={manual}
        ><FileText /><span><b>{t('login.pasteTitle')}</b><small>{t('login.pasteHint')}</small></span
        ><ChevronRight /></button
      >
    </div>
  </Modal>
{:else if mode === 'manual'}
  <YouTubeImport close={() => (mode = null)} done={updated} />
{:else if mode === 'extension'}
  <Modal title={t('login.extension')} close={() => (mode = null)} width={540}>
    <ol class="steps">
      <li>{t('login.extensionStep1')}</li>
      <li>{t('login.extensionStep2')}</li>
      <li>{t('login.extensionStep3')}</li>
    </ol>
    {#if folder}<input
        aria-label={t('login.extensionFolder')}
        readonly
        value={folder}
        onclick={(e) => e.currentTarget.select()}
      />{/if}
    <div class="modal-actions">
      <button class="soft" type="button" onclick={() => (mode = 'choose')}>{t('common.back')}</button>
      <button class="primary" type="button" disabled={busy} onclick={install}
        >{t('login.extensionInstall')}</button
      >
    </div>
  </Modal>
{/if}

<style>
  #youtube-login {
    scroll-margin-top: 85px;
  }
  .login-status {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    line-height: 1.55;
  }
  .login-status :global(svg) {
    flex-shrink: 0;
  }
  .linked {
    color: var(--connected);
  }
  .warning {
    color: var(--attention);
  }
  .account-actions {
    display: flex;
    gap: 18px;
    margin-top: 10px;
  }
  .methods {
    min-width: 0;
    grid-template-columns: minmax(0, 1fr);
    display: grid;
    gap: 10px;
  }
  .methods button {
    width: 100%;
    min-width: 0;
    white-space: normal;
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 16px;
    text-align: left;
    border: 1px solid var(--line);
    border-radius: 11px;
    background: var(--soft);
    color: var(--ink);
    transition:
      background 180ms ease,
      border-color 180ms ease,
      transform 180ms ease;
  }
  .methods button:hover {
    background: var(--pale);
    border-color: var(--blue);
  }
  .methods button:active {
    transform: scale(0.987);
  }
  .methods button > span {
    min-width: 0;
    flex: 1;
  }
  .methods button :global(svg) {
    flex-shrink: 0;
    color: var(--blue);
  }
  .methods small {
    display: block;
    font-size: 12px;
    color: var(--sub);
    margin-top: 5px;
    font-weight: 400;
    line-height: 1.6;
  }
  .steps {
    padding-left: 22px;
    color: var(--sub);
    line-height: 1.75;
    font-size: 14px;
  }
  .steps li {
    padding-left: 4px;
    margin: 13px 0;
  }
  input {
    width: 100%;
    font-size: 12px;
    margin: 10px 0;
  }
  @media (prefers-reduced-motion: reduce) {
    .methods button {
      transition: none;
    }
  }
</style>
