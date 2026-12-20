<script lang="ts">
  import { t, languageOptions } from '../../i18n/index.svelte'
  import { indicator } from '../../lib/motion'
  import {
    FolderOpen,
    HardDrive,
    Monitor,
    Moon,
    Palette,
    Sun,
    Settings2,
    Power,
    RefreshCw,
    ExternalLink,
  } from '@lucide/svelte'
  import { total, bytes } from '../../lib/format'
  import { confirm, handle, go, ui } from '../../lib/state.svelte'
  import { checkUpdates, updates } from '../../lib/update.svelte'
  import type { Tone } from '../../lib/types'
  import type { Preferences, Snapshot } from '../../lib/types'
  import { api } from '../../lib/api'
  import Select from '../../components/Select.svelte'
  import Toggle from '../../components/Toggle.svelte'
  import Stepper from '../../components/Stepper.svelte'
  let { s, draft = $bindable() }: { s: Snapshot; draft: Preferences } = $props()
  const tones = $derived([
    ['system', t('appearance.system'), Monitor],
    ['light', t('appearance.light'), Sun],
    ['dark', t('appearance.dark'), Moon],
  ] as const)
  const standard = () => s.root + '\\Cache'
  async function pick() {
    try {
      const p = await api.chooseFolder()
      if (p) draft.cacheDir = p
    } catch (e) {
      handle(e)
    }
  }
</script>

<section>
  <h2 class="section-title"><Palette />{t('appearance.title')}</h2>
  <div class="segment sliding" use:indicator>
    {#each tones as [key, label, Icon]}
      <button
        type="button"
        aria-pressed={draft.theme === key}
        onclick={() => (draft.theme = key as Tone)}><Icon />{label}</button
      >
    {/each}
  </div>
  <div class="spread">
    <span>{t('language.label')}</span>
    <div class="language">
      <Select
        wide
        value={draft.language}
        label={t('language.label')}
        options={languageOptions()}
        change={(value) => (draft.language = value as Preferences['language'])}
      />
    </div>
  </div>
  <div class="spread">
    <div>{t('appearance.accent')}<small>{t('appearance.accentHint')}</small></div>
    <Toggle label={t('appearance.accent')} value={draft.accent} change={(v) => (draft.accent = v)} />
  </div>
  <div class="spread">
    {t('appearance.motion')}<Toggle
      label={t('appearance.motion')}
      value={draft.reduced}
      change={(v) => (draft.reduced = v)}
    />
  </div>
</section>
<section>
  <h2 class="section-title"><HardDrive />{t('storage.title')}</h2>
  <div class="label">{t('common.cacheFolder')}</div>
  <div class="row">
    <input aria-label={t('common.cacheFolder')} value={draft.cacheDir || standard()} readonly /><button
      type="button"
      class="line"
      onclick={pick}><FolderOpen />{t('storage.choose')}</button
    >
  </div>
  <small
    >{t('storage.hint')}{#if draft.cacheDir}<button
        type="button"
        class="link"
        onclick={() => (draft.cacheDir = '')}>{t('storage.restore')}</button
      >{/if}</small
  >
  <div class="spread">
    <div>
      {t('storage.capacity')}<small>{t('storage.used', { size: bytes(total(s.bytes)) })}</small>
      {#if draft.quotaGb > 0 && draft.quotaGb < s.prefs.quotaGb && draft.quotaGb * 1e9 < total(s.bytes)}
        <small role="alert" class="error">{t('storage.shrink')}</small>
      {/if}
    </div>
    <div class="unit">
      <input
        aria-label={t('storage.limit')}
        type="number"
        min="1"
        max="100000"
        required
        bind:value={draft.quotaGb}
      />GB
    </div>
  </div>
  <div class="spread">
    {t('storage.cleanup')}<Toggle
      label={t('storage.cleanup')}
      value={draft.cleanup}
      change={(v) => (draft.cleanup = v)}
    />
  </div>
  <div class="spread">
    <div>{t('storage.unknown')}<small>{t('storage.rules')}</small></div>
    <button type="button" class="link" onclick={() => go('sources', 'pending')}
      >{t('storage.manage')}</button
    >
  </div>
</section>
<section>
  <h2 class="section-title"><Settings2 />{t('general.title')}</h2>
  <div class="spread">
    {t('general.login')}<Toggle
      label={t('general.start')}
      value={draft.startup}
      change={(v) => (draft.startup = v)}
    />
  </div>
  <div class="spread">
    <div>{t('general.tray')}<small>{t('general.trayHint')}</small></div>
    <Toggle label={t('general.keepTray')} value={draft.tray} change={(v) => (draft.tray = v)} />
  </div>
  <div class="spread">
    {t('general.logs')}<Stepper label={t('general.logs')} min={1} max={90} bind:value={draft.logDays} />
  </div>
  <div class="spread">
    <button class="link" type="button" onclick={() => api.folder('root').catch(handle)}
      >{t('general.folder')}</button
    >
    <button
      type="button"
      class="line"
      onclick={() =>
        confirm(t('general.quitTitle'), t('general.quitHint'), t('general.exit'), () => api.quit())}
      ><Power />{t('general.quit')}</button
    >
  </div>
</section>
<section>
  <h2 class="section-title"><RefreshCw />{t('update.title')}</h2>
  <div class="spread">
    <div>
      VRCue {s.version} · Windows x64
      <small
        ><button class="link" type="button" onclick={() => api.openRelease().catch(handle)}>
          {t('update.release')}
          <ExternalLink />
        </button></small
      >
    </div>
    <button
      type="button"
      class="line"
      disabled={updates.checking || ui.dirty}
      title={ui.dirty ? t('settings.saveFirst') : undefined}
      onclick={checkUpdates}>{t(updates.checking ? 'update.checking' : 'update.check')}</button
    >
  </div>
  <div class="spread">
    <div>{t('update.auto')}<small>{t('update.hint')}</small></div>
    <Toggle
      label={t('update.auto')}
      value={draft.checkUpdates}
      change={(v) => (draft.checkUpdates = v)}
    />
  </div>
</section>
