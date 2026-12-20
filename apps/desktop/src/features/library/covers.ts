import { t } from '../../i18n/index.svelte'
import { api } from '../../lib/api'
import { attachMedia } from './playback'

// A scrolling library must never spin up dozens of video decoders.
let pending = Promise.resolve()
const unavailable = new Set<string>()
function frame(video: HTMLVideoElement) {
  return new Promise<Blob>((resolve, reject) => {
    const deadline = setTimeout(() => reject(new Error(t('cover.timeout'))), 7500)
    const stop = () => {
      clearTimeout(deadline)
      reject(new Error(t('cover.failed')))
    }
    video.onerror = stop
    video.onloadedmetadata = () => {
      video.currentTime = Math.max(0.01, Math.min(3, video.duration * 0.2))
    }
    video.onseeked = () => {
      try {
        const canvas = document.createElement('canvas')
        canvas.width = 240
        canvas.height = 135
        const scale = Math.max(240 / video.videoWidth, 135 / video.videoHeight)
        const w = video.videoWidth * scale,
          h = video.videoHeight * scale
        canvas.getContext('2d')!.drawImage(video, (240 - w) / 2, (135 - h) / 2, w, h)
        canvas.toBlob(
          (blob) => {
            clearTimeout(deadline)
            blob ? resolve(blob) : stop()
          },
          'image/jpeg',
          0.78,
        )
      } catch {
        stop()
      }
    }
  })
}
async function generate(id: string) {
  const url = await api.thumbnail(id)
  const video = document.createElement('video')
  let playback: ReturnType<typeof attachMedia> | undefined
  try {
    video.crossOrigin = 'anonymous'
    video.muted = true
    video.preload = 'auto'
    const ready = frame(video)
    playback = attachMedia(video, url)
    const [cover] = await Promise.all([ready, playback.ready])
    const data = new Uint8Array(await cover.arrayBuffer())
    await api.saveCover(id, Array.from(data))
    return cover
  } finally {
    await playback?.dispose().catch(() => {})
    await api.revoke(url).catch(() => {})
  }
}
export async function thumbnail(id: string, valid: () => boolean): Promise<Blob | null> {
  const bytes = await api.cover(id)
  if (bytes.byteLength) return new Blob([bytes], { type: 'image/jpeg' })
  if (!valid() || unavailable.has(id)) return null
  let result: Blob | null = null
  pending = pending.then(async () => {
    if (!valid()) return
    try {
      result = await generate(id)
    } catch {
      if (unavailable.size >= 128) unavailable.delete(unavailable.values().next().value!)
      unavailable.add(id)
    }
  })
  await pending
  return result
}
