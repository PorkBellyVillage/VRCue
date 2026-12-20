import { t } from '../i18n/index.svelte'
import { api } from './api'
import { refresh, toast, ui } from './state.svelte'
import { updateIssues } from './types'

export const updates = $state({
  manual: false,
  open: false,
  get checking() {
    return this.manual || ui.summary?.update?.phase === 'checking'
  },
})

export function updateError(issue: unknown) {
  const code = updateIssues.find((value) => value === issue) ?? 'network'
  toast(t(`update.${code}`), true)
}

export async function checkUpdates() {
  if (updates.checking || ui.dirty) return
  updates.manual = true
  try {
    if (!(await api.checkUpdate())) toast(t('update.current'))
  } catch (issue) {
    updateError(issue)
  } finally {
    await refresh()
    updates.manual = false
  }
}
