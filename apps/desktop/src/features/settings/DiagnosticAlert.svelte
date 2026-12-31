<script lang="ts">
  import { CircleAlert } from '@lucide/svelte'
  import Modal from '../../components/Modal.svelte'
  import { t } from '../../i18n/index.svelte'
  import { api } from '../../lib/api'
  import { health, issueTitle } from '../../lib/diagnostics.svelte'
  import { resolver } from '../../lib/resolver.svelte'
  import { go, ui } from '../../lib/state.svelte'
  import { updates } from '../../lib/update.svelte'

  let open = $state(false)
  const root = $derived(ui.summary?.root)
  const running = $derived(resolver.report?.blocker === 'game')
  const signature = $derived(
    health.checking || ui.summary?.welcome
      ? null
      : health.result.required.map((issue) => issue.id).join(','),
  )
  let seen: string[] = []
  let storageKey = ''

  function remember(next: string[]) {
    if (next.join(',') === seen.join(',')) return
    seen = next
    try {
      localStorage.setItem(storageKey, seen.join(','))
    } catch {
      // Retain the in-memory acknowledgement if storage is unavailable.
    }
  }
  function available() {
    return (
      !document.hidden &&
      document.hasFocus() &&
      !ui.summary?.welcome &&
      !ui.dirty &&
      !ui.confirm &&
      !ui.media &&
      !ui.add &&
      !ui.alertsOpen &&
      !updates.open &&
      !document.querySelector('dialog[open]')
    )
  }
  function close(repair = false) {
    open = false
    if (repair) go('diagnostics')
  }

  // Do not acknowledge problems hidden behind onboarding, another dialog or a
  // running game. Removing a fixed issue re-arms it without repeating the rest.
  $effect(() => {
    if (signature === null || root === undefined) return
    const key = 'vrcue.diagnostics.seen.' + root
    if (storageKey !== key) {
      storageKey = key
      try {
        seen = localStorage.getItem(key)?.split(',') ?? []
      } catch {
        seen = []
      }
    }
    const current = signature ? signature.split(',') : []
    remember(seen.filter((id) => current.includes(id)))
    if (!current.length || running) {
      open = false
      return
    }
    if (open) {
      remember(current)
      return
    }
    if (current.every((id) => seen.includes(id))) return

    // Wait for a stable result and for the user to return to this window.
    // Recheck the process immediately before opening a modal.
    let disposed = false
    let timer: ReturnType<typeof setTimeout>
    async function prompt() {
      if (available()) {
        const blocker = await api.bridgeBlocker().catch(() => 'unavailable')
        if (disposed) return
        if (blocker !== 'game' && blocker !== 'unavailable' && available()) {
          remember(current)
          // Diagnostics already displays the same issues and repair actions.
          if (ui.page !== 'diagnostics') open = true
          return
        }
      }
      timer = setTimeout(prompt, 1000)
    }
    timer = setTimeout(prompt, 1200)
    return () => {
      disposed = true
      clearTimeout(timer)
    }
  })
</script>

{#if open && !running && (health.checking || signature)}
  <Modal title={health.summary} close={() => close()} width={490}>
    <p class="modal-note">{t('health.message')}</p>
    <ul>
      {#each health.result.required as issue}
        <li>
          <CircleAlert />
          <div><b>{issueTitle(issue)}</b><small>{t(issue.hint)}</small></div>
        </li>
      {/each}
    </ul>
    {#if health.result.optional.length}
      <p class="sub">{t('health.formats')} · {health.result.optional.map(issueTitle).join(' / ')}</p>
    {/if}
    <div class="modal-actions">
      <button class="soft" onclick={() => close()}>{t('health.later')}</button>
      <button class="primary" onclick={() => close(true)}>{t('health.fix')}</button>
    </div>
  </Modal>
{/if}

<style>
  ul {
    list-style: none;
    padding: 0;
    margin: 15px 0;
  }
  li {
    display: flex;
    gap: 9px;
    padding: 8px 0;
  }
  li + li {
    border-top: 1px solid var(--line);
  }
  li :global(svg) {
    color: var(--danger);
    margin-top: 2px;
  }
  small {
    display: block;
    margin-top: 3px;
    line-height: 1.6;
  }
</style>
