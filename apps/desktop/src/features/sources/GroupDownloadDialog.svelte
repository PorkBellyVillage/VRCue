<script lang="ts">
  import { untrack } from 'svelte'
  import Modal from '../../components/Modal.svelte'
  import Stepper from '../../components/Stepper.svelte'
  import { groupName, t } from '../../i18n/index.svelte'
  import type { DownloadLimits, Group, GroupChange, Preferences } from '../../lib/types'

  let {
    group,
    prefs,
    close,
    edit,
  }: {
    group: Group
    prefs: Preferences
    close: () => void
    edit: (change: GroupChange) => Promise<void>
  } = $props()
  let jobs = $state(untrack(() => group.download?.jobs ?? prefs.jobs))
  let threads = $state(untrack(() => group.download?.threads ?? prefs.threads))
  let saving = $state(false)

  async function save(download: DownloadLimits | null) {
    saving = true
    try {
      await edit({ action: 'download', key: group.key, download })
    } finally {
      saving = false
    }
  }
</script>

<Modal title={t('download.group')} {close} locked={saving}>
  <form
    onsubmit={(e) => {
      e.preventDefault()
      save({ jobs, threads })
    }}
  >
    <h3>{groupName(group.key, group.name)}</h3>
    <p class="sub">{t('download.shared', { jobs: prefs.jobs, threads: prefs.threads })}</p>
    <div class="spread">
      <span>{t('download.jobs')}</span>
      <Stepper label={t('download.jobsLabel')} min={1} max={8} bind:value={jobs} />
    </div>
    <div class="spread">
      <span>{t('download.threads')}</span>
      <Stepper label={t('download.threadsLabel')} min={1} max={32} bind:value={threads} />
    </div>
    <p class="sub" aria-live="polite">
      {jobs > prefs.jobs ? t('download.cappedJobs', { jobs: prefs.jobs }) : t('download.reduce')}
    </p>
    <div class="modal-actions">
      {#if group.download}
        <button type="button" class="link" disabled={saving} onclick={() => save(null)}>
          {t('download.reset')}
        </button>
      {/if}
      <button type="button" class="soft" disabled={saving} onclick={close}>{t('common.cancel')}</button>
      <button type="submit" class="primary" disabled={saving}>{t('common.save')}</button>
    </div>
  </form>
</Modal>

<style>
  h3 {
    overflow-wrap: anywhere;
  }
  .sub {
    margin-top: 6px;
    line-height: 1.6;
  }
  .spread {
    margin-block: 16px;
  }
  .link {
    margin-right: auto;
  }
</style>
