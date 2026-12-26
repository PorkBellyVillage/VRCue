// Run against npm run build. All IPC and requests are local fixtures, including hosts configuration.
import { chromium } from 'playwright-core'
import { execFileSync } from 'node:child_process'
import assert from 'node:assert/strict'
import path from 'node:path'

// Optional real decoder check. Only the local IPC and media origin are mocked.
async function checkPlaybackReplacement(page) {
  const clips = [160, 192, 224].map((width) =>
    execFileSync(
      'ffmpeg.exe',
      [
        '-v',
        'error',
        '-nostdin',
        '-f',
        'lavfi',
        '-i',
        'color=blue:size=' + width + 'x96:rate=12:duration=20',
        '-c:v',
        'libx264',
        '-threads',
        '2',
        '-g',
        '12',
        '-movflags',
        'frag_keyframe+empty_moov+default_base_moof',
        '-f',
        'mp4',
        'pipe:1',
      ],
      { windowsHide: true },
    ),
  )
  let version = 0
  await page.route('https://vrcue.test/fixture.mp4', (route) => {
    const data = clips[version]
    const range = /^bytes=(\d+)-(\d*)$/.exec(route.request().headers().range || '')
    const start = range ? Number(range[1]) : 0
    const end = Math.min(Number(range?.[2] || data.length - 1), data.length - 1)
    return route.fulfill({
      status: range ? 206 : 200,
      contentType: 'video/mp4',
      body: data.subarray(start, end + 1),
      headers: {
        'cache-control': 'no-store',
        'accept-ranges': 'bytes',
        ...(range && { 'content-range': 'bytes ' + start + '-' + end + '/' + data.length }),
      },
    })
  })
  await page.locator('.entry').filter({ hasText: 'd.mp4' }).locator('.item').click()
  await page.locator('dialog .launch').click()
  const video = page.locator('dialog video')
  await video.evaluate((v) => {
    window.events = []
    for (const event of ['pause', 'play', 'loadedmetadata', 'error', 'seeking', 'seeked', 'emptied'])
      v.addEventListener(event, () =>
        window.events.push([event, v.videoWidth, v.paused, v.currentTime, v.duration, v.autoplay]),
      )
  })
  await page.waitForFunction(() => {
    const v = document.querySelector('dialog video')
    return v.currentTime > 0.1 && v.seekable.length && v.seekable.end(0) > 4
  })
  await video.evaluate((v) => (v.currentTime = 4))
  await page.waitForFunction(() => document.querySelector('dialog video').currentTime > 4)
  version++
  await page.evaluate(() => window.replaceVideo())
  await page.waitForFunction(
    () => {
      const v = document.querySelector('dialog video')
      return v.videoWidth === 192 && !v.paused && v.currentTime > 4 && !v.seeking
    },
    null,
    { timeout: 3500 },
  )
  const paused = await video.evaluate((v) => {
    v.pause()
    return v.currentTime
  })
  version++
  await page.evaluate(() => window.replaceVideo())
  await page.waitForFunction(() => {
    const v = document.querySelector('dialog video')
    return v.videoWidth === 224 && v.paused && v.currentTime > 4 && !v.seeking
  })
  assert(Math.abs((await video.evaluate((v) => v.currentTime)) - paused) < 0.15)
  assert.equal(await page.evaluate(() => window.calls.filter(([op]) => op === 'make_preview').length), 1)
  await page.keyboard.press('Escape')
  await page.waitForFunction(() => window.calls.some(([op]) => op === 'revoke_preview'))
  console.log('PASS confirmed replacements restore preview time and preserve play/pause on one URL')
}

const browser = await chromium.launch({ channel: 'msedge', headless: true })
try {
  const page = await browser.newPage({ viewport: { width: 1250, height: 780 } })
  page.setDefaultTimeout(10000)
  const errors = []
  page.on('pageerror', (e) => {
    errors.push(e.message)
    console.error(e.message)
  })
  await page.route('**/*', (route) => {
    const url = new URL(route.request().url())
    if (url.origin !== 'https://vrcue.test') return route.abort()
    return route.fulfill({
      path: path.join('apps/desktop/dist', url.pathname === '/' ? 'index.html' : url.pathname),
    })
  })
  await page.addInitScript(() => {
    if (location.search === '?slow') {
      window.__VRCUE_STARTUP__ = { language: 'zh-CN', theme: 'dark', accent: false, reduced: true }
    }
    const groups = [{ key: 'pending', name: 'Pending', policy: 24 }]
    const counts = [0, 0, 0, 3]
    const summary = {
      systemLanguage: location.search === '?en' ? 'en' : 'zh-CN',
      welcome: true,
      prefs: {
        quotaGb: 100,
        theme: 'light',
        language: 'auto',
        proxy: 'system',
        checkUpdates: true,
        jobs: 3,
        threads: 4,
        limit: 0,
        mediaPort: 17860,
        logDays: 7,
      },
      update: {
        phase: 'idle',
        prompt: location.search === '?update',
        package:
          location.search === '?update'
            ? {
                version: '0.10.0',
                size: 80000000,
                notes: '## 更新内容\n\n- **新增** 自动检查更新\n<img src=x>',
              }
            : null,
        downloaded: 0,
      },
      port: 17860,
      bridgeStamp: 'x',
      maintenance: 'connected',
      rates: [],
      bytes: counts,
      counts,
      groups,
      revision: 0,
      version: '0.9.9',
      alertStamp: '',
      uptime: 1,
    }
    const audit = { verified: true, state: 'active', readOnly: true }
    let items = ['a', 'b', 'c', 'd'].map((id, i) => ({
      id,
      title: id + '.mp4',
      host: 'example.org',
      group: 'pending',
      policy: 24,
      saved: 0,
      size: 20,
      played: 0,
      status: i === 3 ? 'downloading' : 'failed',
      busy: i === 3,
    }))
    window.calls = []
    window.replaceVideo = () => {
      const item = items.find((m) => m.id === 'd')
      item.playbackRevision = (item.playbackRevision || 0) + 1
      summary.revision++
    }
    let cancel
    let network = true
    window.__TAURI_INTERNALS__ = {
      invoke: async (op, args) => {
        window.calls.push([op, args])
        switch (op) {
          case 'snapshot':
            if (location.search === '?slow' && !window.releaseSnapshot)
              await new Promise((resolve) => (window.releaseSnapshot = resolve))
            if (location.search === '?timeout' && !window.lateFailure)
              await new Promise((_, reject) => (window.lateFailure = reject))
            return structuredClone(summary)
          case 'configure':
            summary.prefs = args.settings
            return false
          case 'dismiss_update':
            summary.update.prompt = false
            return
          case 'check_update':
            if (window.unavailable) throw 'unavailable'
            summary.update.prompt = !!summary.update.package
            return summary.update.prompt
          case 'install_update':
            if (args.version !== summary.update.package.version) throw Error('Wrong version')
            summary.update.phase = 'downloading'
            summary.update.downloaded = 40000000
            await new Promise((resolve) => (cancel = resolve))
            summary.update.phase = 'idle'
            return
          case 'cancel_update':
            cancel()
            return
          case 'finish_welcome':
            summary.welcome = false
            if (args.direct !== null) network = args.direct
            return
          case 'codec_status':
            return { automatic: true, running: false, cancelling: false, items: [] }
          case 'bridge_change':
          case 'bridge_status':
            return audit
          case 'connection_report':
            return {
              audit,
              hosts: location.search === '?conflict' ? 'conflict' : 'missing',
              auto: true,
              network,
              blocker: location.search === '?game' ? 'game' : null,
              direct: true,
            }
          case 'route_info':
            return { via: null }
          case 'bridge_blocker':
            return null
          case 'log_page':
            return { rows: [] }
          case 'sources':
            return {
              groups,
              domains: [
                {
                  info: {
                    host: 'example.org',
                    group: 'pending',
                    policy: null,
                    first: 1,
                    last: 1,
                    seen: 1,
                  },
                  counts,
                  bytes: counts,
                },
              ],
            }
          case 'library':
            return { items, total: items.length }
          case 'item':
            return structuredClone(items.find((m) => m.id === args.id))
          case 'make_preview':
            return 'https://vrcue.test/fixture.mp4'
          case 'revoke_preview':
            return
          case 'clean_invalid':
            if (!args.dry) {
              items = items.slice(1)
              summary.revision++
            }
            return [1, 0]
          case 'delete_selected':
            items = items.filter((m) => !args.ids.includes(m.id))
            summary.revision++
            return [args.ids.length, 0]
          default:
            throw Error(op)
        }
      },
    }
  })
  await page.goto('https://vrcue.test/?slow', { waitUntil: 'commit' })
  await page.waitForFunction(() => !!window.releaseSnapshot)
  await page.locator('main [role=status]').waitFor({ timeout: 2000 })
  assert.equal(await page.locator('main [role=status]').innerText(), '正在加载缓存索引…')
  assert.equal(await page.locator('html').getAttribute('data-tone'), 'dark')
  const skeleton = page.locator('main .skeleton')
  assert.equal(await skeleton.locator('.entry').count(), 4)
  assert.equal(await skeleton.locator('.chart').isVisible(), true)
  for (const [width, height] of [
    [880, 590],
    [1250, 780],
  ]) {
    await page.setViewportSize({ width, height })
    assert.equal(
      await page
        .locator('main')
        .evaluate((el) => el.scrollWidth <= el.clientWidth && el.scrollHeight <= el.clientHeight),
      true,
    )
  }
  await page.evaluate(() => document.dispatchEvent(new Event('visibilitychange')))
  await page.waitForTimeout(1200)
  assert.equal(await page.evaluate(() => window.calls.filter(([op]) => op === 'snapshot').length), 1)
  await page.evaluate(() => window.releaseSnapshot())
  await page.locator('dialog').waitFor()
  assert.equal(await skeleton.count(), 0)
  console.log('PASS slow initial snapshot renders loading state without overlapping polls')
  await page.goto('https://vrcue.test/?timeout')
  await page.locator('dialog').waitFor({ timeout: 15000 })
  await page.evaluate(() => window.lateFailure('stale failure'))
  await page.locator('.summary').waitFor()
  assert.equal(await page.locator('main .empty h3').count(), 0)
  console.log('PASS automatic recovery from a missing snapshot and late IPC failure')
  await page.goto('https://vrcue.test/')
  const click = (name) => page.getByRole('button', { name, exact: true }).click()
  await click('自动配置并开始')
  await page.locator('dialog').waitFor({ state: 'detached' })
  assert.deepEqual(await page.evaluate(() => window.calls.filter(([op]) => op === 'finish_welcome')), [
    ['finish_welcome', { direct: true }],
  ])
  await page.locator('.badge').click()
  await page.locator('main .columns dl').waitFor()
  assert.equal(await page.locator('dialog').count(), 0)
  assert.equal(await page.locator('nav [aria-pressed=true]').innerText(), '接入诊断')
  await page.locator('main [role=switch]').nth(2).waitFor()
  assert.equal(await page.locator('main [role=switch][aria-checked=true]').count(), 3)
  console.log('PASS all three diagnostics defaults are enabled')
  await click('视频源')
  await page.locator('.policy + .domains').waitFor()
  await page.locator('.disclosure').click()
  await page.locator('.details .spread').waitFor()
  await page.locator('.disclosure').click()
  await page.locator('.details .spread').waitFor({ state: 'detached' })
  await click('缓存文件')
  if (process.argv.includes('--playback'))
    await checkPlaybackReplacement(page).catch(async (err) => {
      console.log(await page.evaluate(() => window.events))
      throw err
    })
  await click('清理失效缓存')
  await click('确认清理')
  await page.locator('dialog').waitFor({ state: 'detached' })
  await click('管理缓存')
  await page.getByLabel('全选本页').check()
  assert.equal(await page.locator('.entry input:checked').count(), 2)
  assert.equal(await page.locator('.entry input:disabled').count(), 1)
  await click('删除所选')
  await click('取消')
  await page.locator('dialog').waitFor({ state: 'detached' })
  await click('删除所选')
  await click('确认删除')
  await page.locator('dialog').waitFor({ state: 'detached' })
  assert.deepEqual(await page.evaluate(() => window.calls.filter(([op]) => op === 'delete_selected')), [
    ['delete_selected', { ids: ['b', 'c'] }],
  ])
  await click('完成')
  for (const width of [1250, 1062, 910, 880]) {
    await page.setViewportSize({ width, height: 750 })
    assert(
      await page.evaluate(() => document.querySelector('.head').scrollWidth <= innerWidth),
      'header overflow: ' + width,
    )
  }
  await page.goto('https://vrcue.test/?game')
  await click('自动配置并开始')
  await page.locator('dialog').waitFor({ state: 'detached' })
  assert.equal(await page.evaluate(() => window.calls.some(([op]) => op === 'bridge_change')), false)
  assert.equal(
    await page.evaluate(() => window.calls.find(([op]) => op === 'finish_welcome')[1].direct),
    true,
  )
  await page.goto('https://vrcue.test/?conflict')
  await click('自动配置并开始')
  await page.locator('main .columns dl').waitFor()
  assert.equal(await page.evaluate(() => window.calls.some(([op]) => op === 'bridge_change')), false)
  await page.goto('https://vrcue.test/?en')
  await click('Skip direct playback')
  await page.locator('dialog').waitFor({ state: 'detached' })
  assert.equal(await page.evaluate(() => window.calls.some(([op]) => op === 'bridge_change')), false)
  await click('Diagnostics')
  await page.locator('main .columns dl').waitFor()
  assert.equal(
    await page.getByRole('switch', { name: 'Maintain direct playback' }).getAttribute('aria-checked'),
    'false',
  )
  for (const width of [1250, 1192, 1062, 910, 880]) {
    await page.setViewportSize({ width, height: 750 })
    const header = await page.evaluate(() => document.querySelector('.head').scrollWidth)
    assert(header <= width, 'English header overflow: ' + header + 'px at ' + width)
  }
  await click('Settings')
  await click('Check for updates')
  await page.getByText('VRCue is up to date.').waitFor()
  await page.evaluate(() => (window.unavailable = true))
  await click('Check for updates')
  await page.getByText(/No public release/).waitFor()
  await page.goto('https://vrcue.test/?update')
  await page.setViewportSize({ width: 880, height: 590 })
  await click('暂不配置直连')
  const prompt = page.getByRole('dialog', { name: /VRCue 0.10.0/ })
  await prompt.waitFor()
  assert.equal(await prompt.locator('img').count(), 0)
  await click('稍后再说')
  await prompt.waitFor({ state: 'detached' })
  await click('设置')
  const toggle = page.getByRole('switch', { name: '启动时自动检查更新' })
  await toggle.click()
  assert(await page.getByRole('button', { name: '检查更新', exact: true }).isDisabled())
  await click('保存设置')
  await click('检查更新')
  await click('更新并重启')
  await prompt.locator('progress[value="50"]').waitFor()
  await page.keyboard.press('Escape')
  assert(await prompt.isVisible())
  await click('取消')
  await click('稍后再说')
  await prompt.waitFor({ state: 'detached' })
  assert.equal(await toggle.getAttribute('aria-checked'), 'false')
  await page.locator('footer .version').click()
  await prompt.waitFor()
  assert.equal(
    await page.evaluate(() => window.calls.filter(([op]) => op === 'install_update').length),
    1,
  )
  console.log(
    'PASS startup prompt, manual check, private repository, update settings, cancellation and reopen',
  )
  assert.deepEqual(errors, [])
  console.log('PASS welcome, connection routing, domain details, invalid scan, deletion and busy items')
} finally {
  await browser.close()
}
