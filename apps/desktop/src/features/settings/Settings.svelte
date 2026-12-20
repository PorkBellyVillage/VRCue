<script lang="ts">
  import { language, t } from '../../i18n/index.svelte'
  import { CircleCheck } from '@lucide/svelte'
  import { untrack, onDestroy } from 'svelte'
  import type { Preferences, Snapshot } from '../../lib/types'
  import { ui, handle, refresh, toast } from '../../lib/state.svelte'
  import { api } from '../../lib/api'
  import General from './General.svelte'
  import ConnectionSettings from './ConnectionSettings.svelte'
  import './settings.css'
  let { s }: { s: Snapshot } = $props()
  let draft = $state<Preferences>(untrack(() => ({ ...s.prefs })))
  let saving = $state(false)
  let changed = $derived(JSON.stringify(draft) !== JSON.stringify(s.prefs))
  $effect(() => {
    ui.dirty = changed
  })
  let baseline = untrack(() => JSON.stringify(s.prefs))
  $effect(() => {
    const next = JSON.stringify(s.prefs)
    if (next !== baseline && untrack(() => JSON.stringify(draft)) === baseline) draft = { ...s.prefs }
    baseline = next
  })
  $effect(() => {
    language.preview = draft.language
    ui.appearance = { theme: draft.theme, accent: draft.accent, reduced: draft.reduced }
  })
  onDestroy(() => {
    ui.dirty = false
    ui.appearance = null
    language.preview = null
  })
  async function save() {
    saving = true
    try {
      const restart = await api.prefs($state.snapshot(draft))
      await refresh()
      toast(restart ? t('settings.restart') : t('settings.saved'))
    } catch (e) {
      handle(e)
    } finally {
      saving = false
    }
  }
</script>

<form
  class="settings"
  onsubmit={(e) => {
    e.preventDefault()
    save()
  }}
>
  <div class="page-head">
    <h1>{t('nav.settings')}</h1>
    <div class="tools">
      <small>{changed ? t('settings.dirty') : t('settings.portable')}</small>
      <button type="button" class="soft" disabled={!changed} onclick={() => (draft = { ...s.prefs })}
        >{t('settings.undo')}</button
      >
      <button class="primary" type="submit" disabled={!changed || saving}
        ><CircleCheck />{saving ? t('settings.saving') : t('settings.save')}</button
      >
    </div>
  </div>
  <div class="grid">
    <div>
      <General {s} bind:draft />
    </div>
    <div>
      <ConnectionSettings {s} bind:draft />
    </div>
  </div>
</form>
