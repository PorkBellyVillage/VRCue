<script lang="ts">
  import { t, groupName } from '../../i18n/index.svelte'
  import { Copy, FolderOpen, Trash2, Play } from '@lucide/svelte'
  import type { Media } from '../../lib/types'
  import { bytes, time, rules, statusLabel, percent } from '../../lib/format'
  import { api } from '../../lib/api'
  import { ui, confirm, handle, run, toast } from '../../lib/state.svelte'
  import { untrack, onDestroy, tick } from 'svelte'
  import { attachMedia } from './playback'
  import Modal from '../../components/Modal.svelte'
  import Select from '../../components/Select.svelte'
  let { item }: { item: Media } = $props()
  let data = $state<Media>(untrack(() => item))
  let p = $state(untrack(() => String(item.policy)))
  let url = $state(''),
    loading = $state(false),
    error = $state(''),
    video = $state<HTMLVideoElement>()
  let disposed = false
  let playback: ReturnType<typeof attachMedia> | undefined
  let playing = true
  let position = 0
  let restoring = false
  let pendingSeek: number | undefined
  let revision = $derived(ui.summary?.revision)
  async function start() {
    if (loading) return
    loading = true
    error = ''
    playing = true
    position = 0
    restoring = false
    pendingSeek = undefined
    try {
      const path = await api.preview(item.id)
      if (disposed) {
        await api.revoke(path)
        return
      }
      url = path
      await tick()
      if (!video || disposed || url !== path) return
      playback = attachMedia(video, path)
      await playback.ready
      if (!disposed && video && url === path) void video.play().catch(() => {})
    } catch (e) {
      if (!disposed) error = url ? t('preview.error') : String(e)
    } finally {
      loading = false
    }
  }
  function updateItem(info: Media) {
    const changed = (info.playbackRevision ?? 0) > (data.playbackRevision ?? 0)
    data = info
    if (!changed || !playback || !url || !video || disposed || video.ended) return
    // Drop decoder buffers that may still contain bytes from the old file.
    // Only a confirmed replacement triggers a reload, never a generic error.
    if (!video.error && pendingSeek === undefined) position = video.currentTime
    pendingSeek = position > 0 ? position : undefined
    error = ''
    restoring = true
    video.autoplay = false
    video.preload = 'auto'
    video.load()
  }
  function seekWhenReady() {
    if (pendingSeek === undefined || !video || restoring || !url || disposed) return
    // Fragmented files may initially report only the first fragment's duration.
    // Wait for a seekable interval instead of clamping the target to zero.
    const ranges = video.seekable
    for (let i = 0; i < ranges.length; i++) {
      if (ranges.start(i) <= pendingSeek && pendingSeek < ranges.end(i)) {
        const target = pendingSeek
        pendingSeek = undefined
        video.currentTime = target
        return
      }
    }
  }
  function restore() {
    if (!restoring || !video || !url || disposed) return
    restoring = false
    seekWhenReady()
    if (playing) void video.play().catch(() => {})
  }
  async function stop() {
    restoring = false
    pendingSeek = undefined
    const session = playback
    playback = undefined
    const path = url
    url = ''
    await session?.dispose().catch(() => {})
    if (path) await api.revoke(path).catch(() => {})
  }
  function close() {
    ui.media = null
  }
  onDestroy(() => {
    disposed = true
    void stop()
  })
  $effect(() => {
    const id = item.id
    void revision
    let cancelled = false
    api
      .item(id)
      .then((info) => {
        if (!cancelled) updateItem(info)
      })
      .catch((e) => {
        if (!cancelled) error = String(e)
      })
    return () => {
      cancelled = true
    }
  })
  async function copy() {
    try {
      await api.copyLink(data.id)
      toast(t('preview.copied'))
    } catch (e) {
      handle(e)
    }
  }
  function remove() {
    confirm(t('preview.deleteTitle'), t('preview.deleteHint'), t('preview.delete'), async () => {
      await stop()
      if (await run(() => api.task(data.id, 'delete'), t('preview.deleted'))) close()
    })
  }
</script>

<Modal title={t('library.details')} {close} width={1180}>
  <div class="preview">
    <div>
      <div class="player">
        {#if url}
          <!-- svelte-ignore a11y_media_has_caption (Local media may contain its own captions.) -->
          <video
            bind:this={video}
            controls
            playsinline
            autoplay
            onloadedmetadata={restore}
            ondurationchange={seekWhenReady}
            onprogress={seekWhenReady}
            oncanplay={seekWhenReady}
            onseeking={() => (pendingSeek = undefined)}
            onplay={() => (playing = true)}
            onpause={(e) => {
              if (!restoring && !e.currentTarget.error) playing = false
            }}
            ontimeupdate={(e) => {
              if (!restoring && pendingSeek === undefined && !e.currentTarget.error)
                position = e.currentTarget.currentTime
            }}
            onerror={() => (error = t('preview.error'))}
          ></video>
        {:else}
          <button class="launch" onclick={start} disabled={loading}
            ><Play />{loading
              ? t('preview.loading')
              : data.status === 'complete'
                ? t('preview.play')
                : t('preview.stream')}</button
          >
        {/if}
      </div>
      <div class="spread below">
        <small>{data.status === 'complete' ? t('preview.local') : t('preview.partial')}</small>
        {#if url}<button class="link" onclick={stop}>{t('preview.stop')}</button>{/if}
      </div>
      {#if error}<p class="error break">{error}</p>{/if}
    </div>
    <div class="meta">
      <h2 class="break">{data.title}</h2>
      <div class="spread">
        <small>{t('preview.source')}</small><span class="ell">{groupName(data.group, data.source)}</span>
      </div>
      <div class="spread">
        <small>{t('preview.domain')}</small><span class="ell" title={data.host}>{data.host}</span>
      </div>
      <div class="spread">
        <small>{statusLabel(data.status)}</small><span
          >{bytes(data.saved)} / {data.size ? bytes(data.size) : t('library.unknown')}</span
        >
      </div>
      <div class="track"><i style:width={percent(data.saved, data.size) + '%'}></i></div>
      {#if data.error}<p class="error break">{data.error}</p>{/if}
      <div class="spread"><small>{t('library.served')}</small><span>{time(data.played)}</span></div>
      <div class="spread">
        <small>{t('preview.expiry')}</small><span
          >{data.expires ? time(data.expires) : t('policy.keep')}</span
        >
      </div>
      <div class="field">
        <span>{t('common.policy')}</span><Select
          label={t('preview.rule')}
          value={p}
          options={rules()}
          change={(v) => (p = v)}
          wide
        />
      </div>
      {#if Number(p) !== data.policy}<button
          class="primary"
          onclick={async () => {
            if (await run(() => api.setPolicy(data.id, +p), t('preview.saved'))) close()
          }}>{t('common.save')}</button
        >{/if}
      {#if data.relative}<small class="break">{data.relative}</small>{/if}
    </div>
  </div>
  <div class="spread foot">
    <button
      class="icon error"
      title={t('preview.delete')}
      aria-label={t('preview.delete')}
      disabled={data.busy}
      onclick={remove}><Trash2 /></button
    >
    <div class="tools">
      <button
        class="soft"
        disabled={!data.relative}
        onclick={() => api.folder('item', data.id).catch(handle)}
        ><FolderOpen />{t('preview.folder')}</button
      >
      {#if !data.private}<button class="primary" onclick={copy}><Copy />{t('preview.copy')}</button>{/if}
    </div>
  </div>
</Modal>

<style>
  .preview {
    display: grid;
    grid-template-columns: minmax(0, 1fr) clamp(250px, 23vw, 300px);
    gap: 25px;
  }
  .player {
    display: grid;
    place-items: center;
    overflow: hidden;
    background: var(--video);
    aspect-ratio: 16/9;
    max-height: 62vh;
    border-radius: 10px;
    width: 100%;
  }
  .launch {
    color: var(--on-action);
    background: var(--cover-fade);
    border: 1px solid var(--part);
    padding: 11px 20px;
    border-radius: 28px;
    font-size: 15px;
  }
  video {
    display: block;
    width: 100%;
    height: 100%;
    object-fit: contain;
    min-height: 0;
  }
  .player:has(video) {
    grid-template-rows: minmax(0, 1fr);
  }
  .meta {
    display: flex;
    flex-direction: column;
    gap: 14px;
    min-width: 0;
    font-size: 13px;
  }
  .meta small {
    flex-shrink: 0;
  }
  .meta h2 {
    font-size: 18px;
  }
  .below {
    padding-top: 12px;
  }
  .track {
    height: 6px;
    border-radius: 3px;
    overflow: hidden;
    background: var(--track);
  }
  .track i {
    display: block;
    height: 100%;
    background: var(--blue);
  }
  .foot {
    margin-top: 20px;
    padding-top: 15px;
    border-top: 1px solid var(--line);
  }
  button.error {
    color: var(--danger);
  }
  @media (max-width: 850px) {
    .preview {
      grid-template-columns: 1fr;
    }
  }
</style>
