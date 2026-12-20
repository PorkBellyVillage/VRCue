// Real clear, finite HLS and DASH fixtures for WebView2's Media Source path.
import { execFileSync } from 'node:child_process'
import { once } from 'node:events'
import { createServer } from 'node:http'
import path from 'node:path'
import fs from 'node:fs'
import assert from 'node:assert/strict'
import { setTimeout as delay } from 'node:timers/promises'

export async function checkSegmented({ dir, page, nav, byName, shot }, sample, until) {
  const fixtures = fs.mkdtempSync(path.join(dir, 'streams-'))
  for (const [type, opts] of [
    [
      'm3u8',
      ['-f', 'hls', '-hls_time', '2', '-hls_playlist_type', 'vod', '-hls_segment_filename', 'part%d.ts'],
    ],
    ['mpd', ['-f', 'dash', '-seg_duration', '2', '-use_template', '1', '-use_timeline', '1']],
  ]) {
    execFileSync(
      'ffmpeg.exe',
      [
        '-hide_banner',
        '-loglevel',
        'error',
        '-nostdin',
        '-i',
        sample,
        '-f',
        'lavfi',
        '-i',
        'sine=frequency=330:sample_rate=44100:duration=8',
        '-map',
        '0:v:0',
        '-map',
        '1:a:0',
        '-c:v',
        'libx264',
        '-preset',
        'veryfast',
        '-threads',
        '3',
        '-g',
        '48',
        '-keyint_min',
        '48',
        '-sc_threshold',
        '0',
        '-c:a',
        'aac',
        '-b:a',
        '64k',
        '-t',
        '8',
        ...opts,
        'test.' + type,
      ],
      { cwd: fixtures, windowsHide: true },
    )
  }
  const received = new Map()
  const server = createServer((req, res) => {
    const file = req.url.slice(1)
    if (!/^[a-zA-Z0-9._-]+$/.test(file) || !fs.existsSync(path.join(fixtures, file))) {
      res.writeHead(404)
      res.end()
      return
    }
    const data = fs.readFileSync(path.join(fixtures, file))
    const mime = file.endsWith('.m3u8')
      ? 'application/vnd.apple.mpegurl'
      : file.endsWith('.mpd')
        ? 'application/dash+xml'
        : file.endsWith('.ts')
          ? 'video/mp2t'
          : 'video/mp4'
    if (req.method !== 'HEAD') received.set(file, (received.get(file) || 0) + 1)
    res.writeHead(200, { 'Content-Type': mime, 'Content-Length': data.length })
    res.end(data)
  })
  server.listen(0, '127.0.0.1')
  await once(server, 'listening')
  try {
    for (const [suffix, caption] of [
      ['m3u8', 'HLS fixture'],
      ['mpd', 'DASH fixture'],
    ]) {
      await nav(1)
      const covers = path.join(dir, 'Data', 'Covers')
      const before = fs.readdirSync(covers).length
      await byName('添加缓存')
      await page
        .locator('dialog input')
        .first()
        .fill('http://127.0.0.1:' + server.address().port + '/test.' + suffix)
      await page.locator('dialog input').nth(1).fill(caption)
      await byName('加入队列')
      await page
        .locator('.entry')
        .filter({ hasText: caption })
        .locator('.state')
        .filter({ hasText: '已缓存' })
        .first()
        .waitFor()
      await nav(2)
      const entry = page.locator('.entry').filter({ hasText: caption }).first()
      await entry.locator('.item').click()
      await page.locator('.launch').click()
      await page.waitForFunction(() => document.querySelector('video')?.currentTime > 0.12, null, {
        timeout: 16000,
      })
      await page
        .locator('video')
        .first()
        .evaluate((v) => {
          v.currentTime = 5
        })
      await page.waitForFunction(() => document.querySelector('video')?.currentTime > 5.08)
      await shot('segmented-' + suffix)
      await page.keyboard.press('Escape')
      await delay(400)
      await until(() => fs.readdirSync(covers).length > before)
      console.log('PASS ' + caption + ' preview, seek, audio/video and cover')
    }
    assert(received.size > 6)
    assert(
      [...received.values()].every((n) => n === 1),
      JSON.stringify([...received]),
    )
    console.log('PASS preview and thumbnails used only cached fragments')
  } finally {
    server.closeAllConnections()
    server.close()
  }
}
