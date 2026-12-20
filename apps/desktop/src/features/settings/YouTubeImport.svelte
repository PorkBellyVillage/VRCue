<script lang="ts">
  import { t } from '../../i18n/index.svelte'
  import { FileText } from '@lucide/svelte'
  import Modal from '../../components/Modal.svelte'
  import { api } from '../../lib/api'

  let { close, done }: { close: () => void; done: () => Promise<void> } = $props()
  let input: HTMLTextAreaElement
  let filled = $state(false)
  let busy = $state(false)
  let error = $state('')

  function dismiss() {
    if (busy) return
    input.value = ''
    close()
  }
  async function submit(file: boolean) {
    if (busy) return
    error = ''
    const content = file ? undefined : input.value
    if (content !== undefined) {
      if (new TextEncoder().encode(content).length >= 256 * 1024) {
        error = t('login.pasteSize')
        return
      }
      if (
        !content.includes('=') &&
        !content.split(/\r?\n/).some((line) => line.split('\t').length === 7)
      ) {
        error = t('login.pasteError')
        return
      }
    }
    busy = true
    try {
      if (await api.login(false, content)) {
        input.value = ''
        close()
        await done()
      }
    } catch (reason) {
      error = String(reason)
    } finally {
      busy = false
    }
  }
</script>

<Modal title={t('login.pasteTitle')} close={dismiss} width={532}>
  <p>{t('login.pasteHint')}</p>
  <label>
    {t('login.pasteLabel')}
    <textarea
      bind:this={input}
      rows="5"
      spellcheck={false}
      autocomplete="off"
      autocapitalize="off"
      autocorrect="off"
      disabled={busy}
      oninput={() => {
        filled = !!input.value.trim()
        error = ''
      }}
      placeholder={t('login.pastePlaceholder')}
    ></textarea>
  </label>
  {#if error}<p role="alert">{error}</p>{/if}
  <details>
    <summary>{t('login.f12Title')}</summary>
    <ol class="guide">
      <li>{t('login.f12Step1')}</li>
      <li>{t('login.f12Step2')}</li>
      <li>{t('login.f12Step3')}</li>
      <li>{t('login.f12Step4')}</li>
    </ol>
  </details>
  <div class="modal-actions">
    <button class="link row" type="button" disabled={busy} onclick={() => submit(true)}
      ><FileText />{t('login.fromFile')}</button
    >
    <button class="soft" type="button" disabled={busy} onclick={dismiss}>{t('common.cancel')}</button>
    <button class="primary" type="button" disabled={busy || !filled} onclick={() => submit(false)}
      >{t('login.importNow')}</button
    >
  </div>
</Modal>

<style>
  details {
    margin: 12px 0;
    font-size: 13px;
  }
  summary {
    cursor: pointer;
    color: var(--blue);
  }
  .guide {
    color: var(--sub);
    line-height: 1.65;
    padding-left: 20px;
  }
  .guide li {
    margin: 9px 0;
  }
  p {
    color: var(--sub);
    font-size: 13px;
    line-height: 1.55;
    margin: 13px 0;
  }
  label {
    font-size: 13px;
    font-weight: 600;
    display: block;
  }
  textarea {
    display: block;
    width: 100%;
    margin-top: 7px;
    resize: vertical;
    min-height: 110px;
    max-height: 230px;
    padding: 12px;
    line-height: 1.55;
    background: var(--soft);
    border: 1px solid var(--line);
    border-radius: 8px;
    color: var(--ink);
    font: inherit;
    font-weight: 400;
    -webkit-text-security: disc;
  }
  textarea::placeholder {
    -webkit-text-security: none;
    color: var(--sub);
  }
  textarea:focus {
    outline: 2px solid var(--blue);
    outline-offset: 1px;
  }
  [role='alert'] {
    color: var(--danger);
  }
  .link {
    margin-right: auto;
    gap: 6px;
  }
</style>
