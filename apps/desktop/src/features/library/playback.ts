// Load manifest support only for segmented video. Plain files keep the native
// decoder and need no extra media engine.
import { t } from '../../i18n/index.svelte'
import type shaka from 'shaka-player'
export function attachMedia(video: HTMLVideoElement, url: string) {
  let player: shaka.Player | undefined
  let disposed = false
  const local = new URL(url)
  const ready = (async () => {
    if (!/\.(?:m3u8|mpd)$/.test(local.pathname)) {
      video.src = url
      return
    }
    const { default: library } = await import('shaka-player')
    if (disposed) return
    const engine = new library.Player()
    player = engine
    engine.configure('streaming.bufferingGoal', 12)
    engine.configure('streaming.bufferBehind', 6)
    engine.configure('streaming.retryParameters.maxAttempts', 2)
    engine.getNetworkingEngine()?.registerRequestFilter((_kind, request) => {
      const prefix = local.pathname.slice(0, local.pathname.lastIndexOf('/') + 1)
      if (
        !request.uris.every((raw) => {
          const part = new URL(raw, local)
          return part.origin === local.origin && part.pathname.startsWith(prefix)
        })
      )
        throw new Error(t('preview.error'))
    })
    await engine.attach(video)
    if (!disposed) await engine.load(url)
  })()
  return {
    ready,
    async dispose() {
      if (disposed) return
      disposed = true
      video.pause()
      if (player) await player.destroy()
      video.removeAttribute('src')
      video.load()
    },
  }
}
