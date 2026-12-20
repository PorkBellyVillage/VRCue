<script lang="ts">
  import { t } from '../../i18n/index.svelte'
  import { Download } from '@lucide/svelte'
  import { api } from '../../lib/api'
  import { ui, refresh, go, toast } from '../../lib/state.svelte'
  import { rules } from '../../lib/format'
  import Modal from '../../components/Modal.svelte'
  import Select from '../../components/Select.svelte'
  let url = $state(''),
    title = $state(''),
    choice = $state('auto'),
    sending = $state(false),
    error = $state('')
  const entries = $derived([{ value: 'auto', label: t('library.defaultRule') }, ...rules()])
  async function submit() {
    sending = true
    error = ''
    try {
      await api.add(url.trim(), title, choice === 'auto' ? null : Number(choice))
      await refresh()
      ui.add = false
      go('overview')
      toast(t('library.submitted'))
    } catch (e) {
      error = String(e)
    } finally {
      sending = false
    }
  }
</script>

<Modal title={t('library.add')} close={() => (ui.add = false)} width={525}>
  <form
    onsubmit={(e) => {
      e.preventDefault()
      submit()
    }}
  >
    <div class="flow">
      <label class="field"
        >{t('library.url')}
        <input
          type="url"
          required
          placeholder="https://"
          autocomplete="off"
          spellcheck="false"
          maxlength="8192"
          bind:value={url}
        />
        <small>{t('library.support')}</small>
      </label>
      <label class="field"
        >{t('library.name')}<input
          maxlength="140"
          placeholder={t('library.hint')}
          bind:value={title}
        /></label
      >
      <div class="field">
        <span>{t('common.policy')}</span><Select
          label={t('common.policy')}
          value={choice}
          options={entries}
          change={(v) => (choice = v)}
          wide
        />
      </div>
      {#if error}<p class="error break" role="alert">{error}</p>{/if}
    </div>
    <div class="modal-actions">
      <button type="button" class="soft" onclick={() => (ui.add = false)}>{t('common.cancel')}</button
      ><button type="submit" class="primary" disabled={sending || !url.trim()}
        ><Download />{t('library.enqueue')}</button
      >
    </div>
  </form>
</Modal>
