<script lang="ts">
  import { Bell, CircleAlert, TriangleAlert, KeyRound, ScrollText } from '@lucide/svelte'
  import { onMount, tick, untrack } from 'svelte'
  import { indicator } from '../../lib/motion'
  import Modal from '../../components/Modal.svelte'
  import { t } from '../../i18n/index.svelte'
  import { api } from '../../lib/api'
  import { time } from '../../lib/format'
  import { go, toast, ui } from '../../lib/state.svelte'
  import type { LogEntry } from '../../lib/types'

  const day = 86_400_000
  const levels = ['ERROR', 'WARN'] as const
  type Level = (typeof levels)[number]
  const readKey = (level: Level) =>
    level === 'ERROR' ? 'vrcue.errors.readThrough' : 'vrcue.warnings.readThrough'
  let selected = $state<Level | 'ALERT'>('ALERT')
  const stamp = $derived(ui.summary?.alertStamp)
  const locale = $derived(ui.summary?.prefs.language)
  let rows = $state.raw<LogEntry[]>([])
  let now = $state(Date.now())
  let readThrough = $state({ WARN: '', ERROR: '' })
  let readTime = $state({ WARN: 0, ERROR: 0 })
  let initialized = false
  let retry = $state(0)
  let unavailable = $state(false)
  onMount(() => {
    try {
      for (const level of levels) {
        readThrough[level] = localStorage.getItem(readKey(level)) ?? ''
        readTime[level] = Number(localStorage.getItem(readKey(level) + '.time')) || 0
      }
    } catch {
      /* The in-memory cursor also works in a restricted webview. */
    }
    const timer = setInterval(() => (now = Date.now()), 60_000)
    return () => clearInterval(timer)
  })

  // The download message includes its media ID. Keep failures for different videos separate.
  const key = (row: LogEntry) => row.level + '\n' + row.area + '\n' + row.message
  const groups = $derived.by(() => {
    const grouped = new Map<string, { latest: LogEntry; count: number; unread: boolean }>()
    const unseen = { WARN: true, ERROR: true }
    for (const row of rows) {
      if (row.level === 'INFO') continue
      if (row.id === readThrough[row.level] || row.ts < readTime[row.level]) unseen[row.level] = false
      if (row.ts < now - day) continue
      const previous = grouped.get(key(row))
      if (previous) previous.count++
      else grouped.set(key(row), { latest: row, count: 1, unread: unseen[row.level] })
    }
    return [...grouped.values()]
  })
  const unread = $derived(groups.filter((g) => g.unread).length)
  const errors = $derived(groups.filter((g) => g.latest.level === 'ERROR').length)
  const urgent = $derived(groups.filter((g) => g.unread && g.latest.level === 'ERROR').length)
  const label = $derived(
    unread ? t('alerts.unread', { errors: urgent, warnings: unread - urgent }) : t('alerts.title'),
  )
  const tabs = $derived([
    ['ALERT', t('alerts.all'), groups.length],
    ['ERROR', t('logs.ERROR'), errors],
    ['WARN', t('logs.WARN'), groups.length - errors],
  ] as const)
  const visible = $derived(groups.filter((g) => selected === 'ALERT' || g.latest.level === selected))
  const youtube = $derived(visible.some(({ latest }) => /youtube/i.test(latest.message)))

  $effect(() => {
    const cursor = stamp
    void locale
    void retry
    if (cursor === undefined) return
    if (!cursor) {
      initialized = true
      rows = []
      unavailable = false
      return
    }
    let disposed = false
    let timer: ReturnType<typeof setTimeout>
    const load = async () => {
      try {
        const { rows: next } = await api.logs({ level: 'ALERT', since: Date.now() - day })
        if (disposed) return
        if (initialized && next[0]?.id !== rows[0]?.id && !ui.alertsOpen) {
          const cursor = next.findIndex((row) => row.id === rows[0]?.id)
          const changes = next
            .slice(0, cursor < 0 ? next.length : cursor)
            .filter((row) => !rows.some((old) => old.id === row.id))
          // A burst of repeated warnings must not hide a distinct new error.
          const fresh = changes.filter((row) => {
            const previous = rows.find((old) => key(old) === key(row))
            return !previous || row.ts - previous.ts >= 60_000
          })
          const first = fresh.find((row) => row.level === 'ERROR') ?? fresh[0]
          if (
            first &&
            (!ui.notice?.link || (ui.notice.warning && first.level === 'ERROR')) &&
            !document.querySelector('dialog[open]')
          ) {
            toast(
              t('alerts.more', {
                level: t(`logs.${first.level}`),
                area: first.area,
                message: first.message,
              }),
              first.level === 'ERROR',
              'alerts',
              first.level === 'WARN',
            )
          }
        }
        initialized = true
        unavailable = false
        rows = next
        now = Date.now()
      } catch {
        if (disposed) return
        unavailable = true
        timer = setTimeout(() => retry++, 5000)
      }
    }
    void load()
    return () => {
      disposed = true
      clearTimeout(timer)
    }
  })

  $effect(() => {
    if (!ui.alertsOpen) {
      selected = 'ALERT'
      return
    }
    const viewed = selected === 'ALERT' ? levels : [selected]
    const latest = rows
    untrack(() => {
      if (ui.notice?.link === 'alerts') ui.notice = null
      for (const level of viewed) {
        const id = latest.find((row) => row.level === level)?.id
        if (!id || id === readThrough[level]) continue
        readThrough[level] = id
        readTime[level] = latest.find((row) => row.id === id)?.ts ?? 0
        try {
          localStorage.setItem(readKey(level), id)
          localStorage.setItem(readKey(level) + '.time', String(readTime[level]))
        } catch {
          /* The cursor remains valid in memory. */
        }
      }
    })
  })

  async function settings() {
    ui.alertsOpen = false
    if (ui.page !== 'settings') go('settings')
    await tick()
    document.getElementById('youtube-login')?.scrollIntoView({ block: 'center' })
  }
  async function logs() {
    const filter = selected
    ui.alertsOpen = false
    if (ui.page === 'logs' && ui.filter === filter) {
      ui.filter = ''
      await tick()
    }
    go('logs', '', filter)
  }
</script>

<button
  class="icon alerts"
  class:attention={unread || unavailable}
  class:caution={!urgent && !unavailable && unread > 0}
  aria-label={label}
  title={label}
  aria-haspopup="dialog"
  onclick={() => (ui.alertsOpen = true)}
>
  {#if urgent || unavailable}<CircleAlert />{:else if unread}<TriangleAlert />{:else}<Bell />{/if}
  {#if unread || unavailable}
    <span aria-hidden="true">{unavailable ? '!' : unread > 99 ? '99+' : unread}</span>
  {/if}
</button>
{#if ui.alertsOpen}
  <Modal title={t('alerts.title')} width={580} close={() => (ui.alertsOpen = false)}>
    {#if unavailable}<p role="alert">{t('service.readFailed')}</p>{/if}
    {#if groups.length}
      <small>{t('alerts.window')}</small>
      <div class="segment sliding alert-tabs" use:indicator>
        {#each tabs as [id, name, count]}
          <button aria-pressed={selected === id} onclick={() => (selected = id)}>{name} {count}</button>
        {/each}
      </div>
      {#key selected}
        <ul class="incidents">
          {#each visible as { latest, count } (key(latest))}
            <li class:caution={latest.level === 'WARN'}>
              <div class="row">
                <span class="severity"
                  >{#if latest.level === 'WARN'}<TriangleAlert />{:else}<CircleAlert />{/if}{t(
                    `logs.${latest.level}`,
                  )}</span
                >
                <strong>{latest.area}</strong>
                {#if count > 1}<b>{t('alerts.repeat', { count })}</b>{/if}
                <time datetime={new Date(latest.ts).toISOString()}>{time(latest.ts)}</time>
              </div>
              <p class="break">{latest.message}</p>
            </li>
          {:else}
            <li class="modal-note">{t('alerts.emptyLevel')}</li>
          {/each}
        </ul>
      {/key}
    {:else if !unavailable}
      <p class="modal-note">{t('alerts.none')}</p>
    {/if}
    <div class="modal-actions">
      <button class="soft" onclick={logs}
        ><ScrollText />{t(
          selected === 'WARN'
            ? 'alerts.warnLogs'
            : selected === 'ERROR'
              ? 'alerts.errorLogs'
              : 'alerts.logs',
        )}</button
      >
      {#if youtube}<button class="primary" onclick={settings}><KeyRound />{t('alerts.settings')}</button
        >{/if}
    </div>
  </Modal>
{/if}

<style>
  .alerts {
    position: relative;
  }
  .alerts,
  .incidents li {
    --severity: var(--danger);
  }
  .alerts.caution,
  .incidents li.caution {
    --severity: var(--attention);
  }
  .alerts.attention,
  .severity {
    color: var(--severity);
  }
  .severity {
    display: inline-flex;
    gap: 6px;
    align-items: center;
    font-weight: 650;
  }
  .alert-tabs {
    margin-top: 14px;
  }
  .alerts span {
    position: absolute;
    top: -3px;
    right: -5px;
    min-width: 16px;
    padding: 0 4px;
    border-radius: 12px;
    background: var(--severity);
    color: var(--dialog);
    font-size: 10px;
    font-weight: 700;
    line-height: 16px;
    animation: appear 180ms var(--ease);
  }
  .incidents {
    margin: 12px 0 0;
    padding: 0;
    max-height: 53vh;
    overflow: auto;
    overscroll-behavior: contain;
    scrollbar-width: thin;
    white-space: normal;
    list-style: none;
  }
  li:hover {
    background-color: var(--wash);
  }
  li {
    transition: background-color var(--row-hover);
    border-top: 1px solid var(--line);
    padding: 15px 4px;
  }
  strong {
    font-size: 14px;
  }
  b {
    color: var(--severity);
    font-size: 12px;
  }
  time {
    margin-left: auto;
    font-size: 12px;
    color: var(--sub);
    font-variant-numeric: tabular-nums;
  }
  p {
    margin: 7px 0 0 25px;
    line-height: 1.6;
    font-size: 14px;
    font-weight: 400;
  }
  .modal-actions {
    flex-wrap: wrap;
  }
</style>
