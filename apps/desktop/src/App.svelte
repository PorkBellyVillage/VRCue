<script lang="ts">
  import { t, currentLanguage, language, type Language } from './i18n/index.svelte'
  import { indicator } from './lib/motion'
  import { onMount, untrack } from 'svelte'
  import { resolver, inspectResolver } from './lib/resolver.svelte'
  import { health, monitorDiagnostics, updateCodecs } from './lib/diagnostics.svelte'
  import DiagnosticAlert from './features/settings/DiagnosticAlert.svelte'
  import {
    Activity,
    Archive,
    Network,
    ScrollText,
    Settings2,
    Cable,
    Moon,
    Sun,
    HardDrive,
    Radio,
    CircleCheck,
    CircleAlert,
    TriangleAlert,
    X,
    FolderOpen,
  } from '@lucide/svelte'
  import logo from './assets/logo.svg'
  import night from './assets/logo-dark.svg'
  import Overview from './features/overview/Overview.svelte'
  import LoadingOverview from './features/overview/LoadingOverview.svelte'
  import Cache from './features/library/Cache.svelte'
  import Sources from './features/sources/Sources.svelte'
  import AlertCenter from './features/logs/AlertCenter.svelte'
  import Logs from './features/logs/Logs.svelte'
  import Settings from './features/settings/Settings.svelte'
  import AddVideo from './features/library/AddVideo.svelte'
  import Preview from './features/library/Preview.svelte'
  import Welcome from './features/settings/Welcome.svelte'
  import UpdateDialog from './features/settings/UpdateDialog.svelte'
  import { checkUpdates, updates } from './lib/update.svelte'
  import ConnectionDiagnostics from './features/settings/ConnectionDiagnostics.svelte'
  import Modal from './components/Modal.svelte'
  import { api } from './lib/api'
  import { ui, refresh, poll, applyTheme, go, run, tone, handle, toast } from './lib/state.svelte'
  import { pages, type View } from './lib/types'

  // The desktop already knows the display preferences before the first snapshot.
  type Startup = NonNullable<typeof ui.appearance> & { language: Language }
  const startup = (window as Window & { __VRCUE_STARTUP__?: Startup }).__VRCUE_STARTUP__
  if (startup) {
    language.system = startup.language
    // Apply the native palette before buttons mount and start color transitions.
    applyTheme(startup.theme, startup.accent, startup.reduced)
  }

  const icons = {
    overview: Activity,
    cache: Archive,
    sources: Network,
    logs: ScrollText,
    diagnostics: Cable,
    settings: Settings2,
  }
  $effect(() => {
    document.documentElement.lang = currentLanguage()
    ui.notice = null
    document.title = t('app.title')
  })
  let summary = $derived(ui.summary)
  const next = $derived(summary?.update?.package)
  // Let the welcome guide and any active dialog finish first. A later
  // snapshot retries the prompt while the native session keeps it pending.
  $effect(() => {
    if (
      summary?.update?.prompt &&
      !summary.welcome &&
      !ui.dirty &&
      !ui.add &&
      !ui.confirm &&
      !ui.media &&
      !ui.alertsOpen &&
      !document.querySelector('dialog[open]')
    ) {
      updates.open = true
    }
  })
  // Snapshot polling replaces the whole object. Run the expensive checks only
  // when inputs to the saved route or the native bridge actually change.
  const diagnosticKey = $derived.by(() => {
    if (!summary) return
    const p = summary.prefs
    return JSON.stringify([
      summary.bridgeStamp,
      summary.port,
      summary.welcome,
      p.proxy,
      p.host,
      p.port,
      p.protocol,
    ])
  })
  $effect(() => {
    if (diagnosticKey !== undefined)
      untrack(() => {
        void inspectResolver()
        void updateCodecs()
      })
  })
  onMount(monitorDiagnostics)
  const level = $derived(health.result.level)
  const connected = $derived(resolver.info?.state === 'active' && resolver.info.verified)
  const original = $derived(resolver.info?.state === 'original')
  let announced = ''
  $effect(() => {
    const code = summary?.maintenance
    if (code && code !== announced && !health.checking) {
      announced = code
      if (level === 'ready' && (code === 'connected' || code === 'upgraded'))
        untrack(() => {
          if (!ui.notice) toast(t(code === 'connected' ? 'bridge.autoReady' : 'bridge.autoUpgrade'))
        })
    }
  })
  const service = $derived.by(() => {
    if (!summary?.port)
      return [summary ? t('service.down') : t('service.loading'), t('service.unavailable')]
    if (summary.maintenance === 'checking') return [t('service.auto'), t('service.autoHint')]
    if (health.checking) return [t('health.checking'), t('diagnosis.wait')]
    if (level === 'ready') return [t('service.linked'), t('health.passed')]
    if (level === 'limited') return [t('health.limited'), health.summary]
    if (connected) return [t('health.linkedIssue'), health.summary]
    if (resolver.info?.state === 'disconnected')
      return [t('service.original'), t('bridge.connectionHint')]
    if (summary.maintenance === 'waiting') return [t('service.waiting'), t('diagnosis.waitAuto')]
    if (resolver.info?.state === 'missing') return [t('service.missing'), t('bridge.firstRun')]
    if (original) return [t('service.original'), health.summary]
    return [t('service.review'), health.summary]
  })
  let systemDark = $state(matchMedia('(prefers-color-scheme: dark)').matches)
  let notice: HTMLDivElement
  let appearance = $derived(ui.appearance ?? summary?.prefs ?? startup)
  let dark = $derived(tone(appearance?.theme ?? 'system', systemDark) === 'dark')
  let pending = $state(false)
  $effect(() => {
    void systemDark
    if (appearance) applyTheme(appearance.theme, appearance.accent, appearance.reduced)
  })
  let accentEnabled = $derived(appearance?.accent || false)
  $effect(() => {
    const root = document.documentElement
    if (!accentEnabled) {
      root.style.removeProperty('--windows-accent')
      return
    }
    let current = true
    const read = async () => {
      if (document.hidden) return
      const color = await api.accent().catch(() => null)
      if (current && color && /^#[a-f0-9]{6}$/i.test(color))
        root.style.setProperty('--windows-accent', color)
    }
    void read()
    const timer = setInterval(read, 5000)
    window.addEventListener('focus', read)
    return () => {
      current = false
      clearInterval(timer)
      window.removeEventListener('focus', read)
    }
  })
  $effect(() => {
    if (ui.notice && notice && !notice.matches(':popover-open')) notice.showPopover()
    if (!ui.notice && notice?.matches(':popover-open')) notice.hidePopover()
  })
  onMount(() => {
    const media = matchMedia('(prefers-color-scheme: dark)')
    const update = () => (systemDark = media.matches)
    media.addEventListener('change', update)
    poll()
    const onVisible = () => {
      if (!document.hidden) poll()
    }
    const timer = setInterval(onVisible, 1000)
    document.addEventListener('visibilitychange', onVisible)
    return () => {
      clearInterval(timer)
      media.removeEventListener('change', update)
      document.removeEventListener('visibilitychange', onVisible)
    }
  })
  function navigate(v: View) {
    if (ui.page === v) return
    go(v)
  }
  async function accept() {
    const act = ui.confirm?.action
    if (!act || pending) return
    pending = true
    try {
      await act()
      ui.confirm = null
    } catch (e) {
      handle(e)
    } finally {
      pending = false
    }
  }
  function toggleTheme() {
    const value = summary
    if (!value || ui.dirty) return
    run(() => api.prefs({ ...value.prefs, theme: dark ? 'light' : 'dark' }))
  }
</script>

<header>
  <div class="wrap head">
    <img alt="VRCue" class="brand" src={dark ? night : logo} width="122" height="29" />
    <nav class="sliding" use:indicator aria-label={t('nav.workspace')}>
      {#each pages as id (id)}
        {@const Icon = icons[id]}
        <button aria-pressed={ui.page === id} onclick={() => navigate(id)}
          ><Icon />{t(`nav.${id}`)}</button
        >
      {/each}
    </nav>
    <div class="service">
      <button
        class="badge"
        onclick={() => go('diagnostics')}
        class:ready={level === 'ready'}
        class:attention={level === 'limited'}
        class:problem={level === 'repair'}
        title={service[1]}>{service[0]}</button
      >
      <AlertCenter />
      <button
        class="icon"
        aria-label={t('common.theme')}
        title={ui.dirty ? t('settings.saveFirst') : t('common.theme')}
        disabled={ui.dirty}
        onclick={toggleTheme}
        >{#if dark}<Sun />{:else}<Moon />{/if}</button
      >
    </div>
  </div>
</header>
<main>
  {#if ui.fault}
    <div class="empty">
      <CircleAlert />
      <h3>{t('service.readFailed')}</h3>
      <p class="break">{ui.fault}</p>
      <button class="primary" onclick={refresh}>{t('service.retry')}</button>
    </div>
  {:else if summary}
    {#key ui.page}
      <div class="wrap view" style:--direction={ui.direction}>
        {#if ui.page === 'overview'}<Overview s={summary} />
        {:else if ui.page === 'cache'}<Cache s={summary} />
        {:else if ui.page === 'sources'}<Sources />
        {:else if ui.page === 'logs'}{#key ui.filter}<Logs />{/key}
        {:else if ui.page === 'diagnostics'}<ConnectionDiagnostics s={summary} />
        {:else}<Settings s={summary} />{/if}
      </div>
    {/key}
  {:else}
    <div class="wrap loading"><LoadingOverview /></div>
  {/if}
</main>
{#if summary}
  <footer class="wrap">
    <button class="cachepath" onclick={() => api.folder('cache').catch(handle)} title={summary.cache}
      ><HardDrive />{t('common.cacheFolder')}<span class="ell">{summary.cache}</span></button
    >
    <button class="row" onclick={() => navigate('settings')}
      ><Radio />{summary.prefs.proxy === 'system'
        ? t('proxy.system')
        : summary.prefs.proxy === 'manual'
          ? t('proxy.manual', { protocol: summary.prefs.protocol.toUpperCase() })
          : t('proxy.direct')}<span>127.0.0.1:{summary.port || '—'}</span></button
    >
    <button
      class="version"
      class:blue={!!next}
      disabled={ui.dirty || updates.checking}
      title={ui.dirty ? t('settings.saveFirst') : t(next ? 'update.title' : 'update.check')}
      onclick={() => (next ? (updates.open = true) : checkUpdates())}
    >
      v{summary.version}{#if next}
        → v{next.version}{:else if updates.checking}
        · {t('update.checking')}{/if}
    </button>
  </footer>
{/if}
<DiagnosticAlert />
{#if summary?.welcome}<Welcome s={summary} />{/if}
{#if updates.open && summary?.update?.package}
  <UpdateDialog status={summary.update} release={summary.update.package} current={summary.version} />
{/if}
{#if ui.add}<AddVideo />{/if}
{#if ui.media}<Preview item={ui.media} />{/if}
{#if ui.confirm}
  <Modal title={ui.confirm.heading} close={() => (ui.confirm = null)}>
    <p class="modal-note">{ui.confirm.text}</p>
    <div class="modal-actions">
      <button class="soft" onclick={() => (ui.confirm = null)}>{t('common.cancel')}</button><button
        class="danger"
        disabled={pending}
        onclick={accept}>{ui.confirm.accept}</button
      >
    </div>
  </Modal>
{/if}
<div popover="manual" class="notice" bind:this={notice} role="status">
  {#if ui.notice}
    {#if ui.notice.warning}<TriangleAlert color="var(--old)" />{:else if ui.notice.error}<CircleAlert
      />{:else}<CircleCheck />{/if}
    <span class="break">{ui.notice.text}</span>
    {#if ui.notice.link === 'alerts'}
      <button class="row" onclick={() => (ui.alertsOpen = true)}>{t('alerts.details')}</button>
    {:else if ui.notice.link}<button
        class="row"
        onclick={() => api.folder(ui.notice?.link === 'logs' ? 'logs' : 'exports').catch(handle)}
        ><FolderOpen />{t('common.openFolder')}</button
      >{/if}
    <button class="icon" aria-label={t('common.closeNotice')} onclick={() => (ui.notice = null)}
      ><X /></button
    >
  {/if}
</div>

<style>
  :global(#app) {
    height: 100dvh;
    display: grid;
    grid-template-rows: auto minmax(0, 1fr) auto;
    overflow: hidden;
  }
  main {
    overflow: hidden auto;
    overscroll-behavior: contain;
    scrollbar-gutter: stable both-edges;
    scrollbar-width: thin;
    min-width: 0;
  }
  .view,
  .loading {
    width: calc(min(100vw, 1600px) - 2 * var(--edge));
    padding-inline: 0;
    padding-bottom: 12px;
  }
  .loading {
    height: 100%;
    overflow: hidden;
    padding-bottom: 48px;
  }
  header {
    border-bottom: 1px solid var(--line);
  }
  .head,
  nav,
  .service,
  footer {
    display: flex;
    align-items: center;
  }
  .head {
    height: 65px;
    gap: clamp(18px, 3.4vw, 58px);
  }
  .brand {
    width: 125px;
    height: auto;
    flex-shrink: 0;
  }
  nav {
    height: 100%;
    gap: clamp(14px, 1.85vw, 32px);
  }
  nav button {
    position: relative;
    height: 100%;
    font-weight: 540;
    gap: 7px;
    color: var(--sub);
  }
  nav button[aria-pressed='true'] {
    color: var(--blue);
    font-weight: 640;
  }
  nav::before {
    bottom: -1px;
    height: 3px;
    background: var(--blue);
    border-radius: 3px 3px 0 0;
  }
  .service {
    margin-left: auto;
    font-size: 13px;
    font-weight: 550;
    gap: 18px;
    white-space: nowrap;
  }
  .service .badge {
    display: inline-flex;
    align-items: center;
    gap: 10px;
  }
  .service .badge:before {
    content: '';
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--part);
  }
  .service .ready {
    color: var(--connected);
  }
  .service .attention {
    color: var(--attention);
  }
  .service .attention:before {
    background: var(--old);
  }
  .service .problem {
    color: var(--danger);
  }
  .service .problem:before {
    background: var(--danger);
    box-shadow: 0 0 0 4px color-mix(in srgb, var(--danger) 12%, transparent);
  }
  .service .ready:before {
    background: var(--ok);
    box-shadow: 0 0 0 4px var(--ok-bg);
  }
  footer {
    border-top: 1px solid var(--line);
    justify-content: space-between;
    gap: 24px;
    padding-block: 13px;
    min-height: 48px;
    font-size: 12px;
    color: var(--sub);
  }
  footer button {
    font-weight: 550;
    gap: 9px;
  }
  footer button span {
    font-weight: 400;
  }
  .version {
    border-left: 1px solid var(--line);
    padding-left: 18px;
    flex-shrink: 0;
    font-variant-numeric: tabular-nums;
  }
  .cachepath {
    min-width: 0;
    margin-right: auto;
  }
  .notice {
    max-width: min(90vw, 850px);
    padding: 10px 12px 10px 17px;
    border: none;
    border-radius: 10px;
    box-shadow: var(--layer-shadow);
    background: var(--tip);
    color: var(--on-tip);
    margin: 0 auto 58px;
    inset: auto 0 0;
  }
  .notice:popover-open {
    display: flex;
    gap: 10px;
    align-items: center;
    animation: appear 0.22s var(--ease);
  }
  .notice button,
  .notice button:hover {
    color: var(--tip-hint);
  }
  @media (max-width: 1190px) {
    .head {
      gap: 28px;
    }
    .brand {
      width: 106px;
    }
    nav {
      gap: 17px;
    }
    nav button {
      font-size: 13px;
      gap: 5px;
    }
    .service {
      gap: 7px;
      font-size: 12px;
    }
  }
  @media (max-width: 1060px) {
    nav button :global(svg.lucide) {
      display: none;
    }
    .head {
      gap: 16px;
    }
  }
  @media (max-width: 895px) {
    .head {
      height: auto;
      flex-wrap: wrap;
      padding-top: 13px;
      gap: 4px;
    }
    nav {
      order: 3;
      justify-content: space-between;
      gap: 6px;
      width: 100%;
      height: 48px;
    }
    nav button :global(svg.lucide) {
      display: none;
    }
    footer {
      flex-wrap: wrap;
    }
  }
</style>
