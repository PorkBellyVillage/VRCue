// Render the built app with synthetic IPC only. No desktop process, user profile or media files.
import assert from 'node:assert/strict'
import fs from 'node:fs'
import path from 'node:path'
import { chromium } from 'playwright-core'

const version = JSON.parse(fs.readFileSync('apps/desktop/package.json', 'utf8')).version
const views = {
  overview: '.plot polyline',
  cache: '.entry .thumb img',
  sources: '.domain',
  diagnostics: 'section dl dd',
  settings: '.settings input[readonly]',
}

function installDemo({ language, version }) {
  const title = (zh, en) => (language === 'en' ? en : zh)
  const now = Date.UTC(2026, 8, 12, 12, 36)
  const groups = [
    ['pending', 'Pending', 24],
    ['pypy', 'PyPyDance', 0],
    ['wanna', 'WannaDance', 0],
    ['dudufit', 'DuDuFit', 0],
    ['yt', 'YouTube', 168],
    ['worlds', title('世界巡游', 'World tours'), 720],
    ['live', title('现场演出', 'Live sets'), 0],
  ].map(([key, name, policy]) => ({
    key,
    name,
    policy,
    download: key === 'pypy' ? { jobs: 3, threads: 4 } : null,
  }))
  const domains = []
  // Keep the overview totals and the source breakdown in sync, including partial files.
  function domain(group, host, counts, mb) {
    domains.push({
      info: { host, group, seen: counts.reduce((a, b) => a + b) * 3, last: now, policy: null },
      counts,
      bytes: mb.map((n) => n * 1e6),
      recent: true,
    })
  }
  domain('pending', 'media.example.org', [0, 4, 0, 0], [0, 682, 0, 0])
  domain('pending', 'video.example.net', [0, 2, 1, 0], [0, 368, 235, 0])
  domain('pypy', 'api.pypy.dance', [87, 9, 0, 1], [14260, 1850, 0, 428])
  domain('pypy', 'jd.pypy.moe', [48, 6, 2, 0], [8370, 1200, 420, 0])
  domain('wanna', 'api.udon.dance', [55, 0, 0, 1], [9870, 0, 0, 146])
  domain('wanna', 'api.wannadance.online', [21, 0, 0, 0], [3400, 0, 0, 0])
  domain('dudufit', 'api.dudufit.dance', [38, 0, 0, 0], [6200, 0, 0, 0])
  domain('yt', 'www.youtube.com', [0, 32, 3, 1], [0, 8600, 1300, 312])
  domain('yt', 'youtu.be', [0, 12, 0, 0], [0, 3250, 0, 0])
  domain('worlds', 'tours.example.org', [0, 18, 0, 0], [0, 6800, 0, 0])
  domain('live', 'stage.example.org', [16, 0, 0, 0], [4800, 0, 0, 0])
  const totals = (field) => [0, 1, 2, 3].map((i) => domains.reduce((sum, d) => sum + d[field][i], 0))
  const counts = totals('counts')
  const total = counts.reduce((a, b) => a + b)
  const queued = [
    [title('霓虹节拍 · 舞蹈练习', 'Neon Beat · Dance Practice'), 'pypy', 486, 428],
    [title('云海之上 · 4K 延时', 'Above the Clouds · 4K'), 'yt', 524, 312],
    [title('星光舞台 · 夏日篇', 'Starlight · Summer Stage'), 'wanna', 620, 146],
  ]
  const cached = [
    [title('落日海岸 · 世界巡游', 'Sunset Coast · World Tour'), 'worlds', 362],
    [title('蓝色时刻 · 现场版', 'Blue Hour · Live Session'), 'live', 285],
    [title('薄荷微风 · 双人舞', 'Mint Breeze · Duet'), 'pypy', 148],
    [title('山谷回声 · 航拍 4K', 'Valley Echoes · Aerial 4K'), 'yt', 516],
    [title('银河列车 · 舞蹈练习', 'Galaxy Express · Dance Mix'), 'wanna', 172],
    [title('清晨律动 · 热身', 'Morning Flow · Warm-up'), 'dudufit', 126],
    [title('粉色晚霞 · 城市漫步', 'Rose Skies · City Walk'), 'yt', 408],
    [title('深海之光 · 沉浸之旅', 'Ocean Lights · Deep Dive'), 'worlds', 332],
    [title('原野之歌 · 春日篇', 'Meadow Song · Spring'), 'pypy', 196],
    [title('月光派对 · 舞台版', 'Moonlight · Stage Mix'), 'wanna', 218],
  ]
  const media = [...cached, ...queued].map(([title, group, size, saved], i) => {
    const { name, policy } = groups.find((g) => g.key === group)
    return {
      id: String(i),
      title,
      group,
      source: name,
      policy,
      host: domains.find((d) => d.info.group === group).info.host,
      size: size * 1e6,
      saved: (saved ?? size) * 1e6,
      played: saved ? 0 : now - i * (i + 3) * 60000,
      bucket: saved ? 3 : policy ? 1 : 0,
      status: saved ? 'downloading' : 'complete',
    }
  })
  const download = [
    6.1, 7.3, 6.8, 8, 11, 12.4, 11.8, 13.2, 12.7, 14, 12.1, 9.3, 9.8, 8.2, 7.9, 8.6, 11.2, 10.7, 14.4,
    16.9, 16.4, 18.3, 16.7, 15.6, 16.1, 13.3, 10.2, 10.8, 9.6, 11.2, 10.1, 8.4, 8.8, 11.3, 14.5, 13.8,
    15.1, 14.2, 12.9, 12.3, 13.4, 16.8, 17.4, 18.8, 17.3, 18, 16.6, 14.3, 15.4, 13.1, 10.3, 9.8, 11,
    10.4, 12.8, 15.6, 14.2, 15.8, 17.1, 16.4,
  ]
  const rates = download.map((n, i) => [
    now - (59 - i) * 1000,
    Math.round(n * 1e6),
    Math.round(
      1e6 * (1.6 + 0.6 * Math.sin(i / 2) + 0.4 * Math.cos(i * 1.7) + 3.6 * Math.sin((i + 2) / 6) ** 6),
    ),
  ])
  const prefs = {
    language,
    theme: 'light',
    cacheDir: '',
    quotaGb: 100,
    cleanup: true,
    jobs: 3,
    threads: 6,
    limit: 25,
    preload: true,
    proxy: 'system',
    mediaPort: 17860,
    logDays: 7,
    watch: true,
    tray: true,
    checkUpdates: true,
  }
  const summary = {
    prefs,
    update: { phase: 'idle', prompt: false, package: null },
    version,
    systemLanguage: language,
    cache: '',
    root: '.',
    port: prefs.mediaPort,
    bridgeStamp: 'demo',
    alertStamp: '',
    revision: 1,
    uptime: 3600,
    groups,
    counts,
    bytes: totals('bytes'),
    rates,
    requests: 362,
    hits: 318,
    active: queued.length,
    players: 42,
    vrchat: 306,
    resolver: true,
    deno: true,
  }
  const audit = { state: 'active', verified: true, readOnly: true, version }
  const items = ['vp9', 'av1', 'hevc', 'ac3', 'mpeg2', 'vorbis', 'h264', 'aac'].map((codec) => ({
    codec,
    status: 'ready',
  }))

  // Generate tiny video posters locally so a screenshot can never expose a cached frame.
  async function cover(id) {
    const canvas = document.createElement('canvas')
    canvas.width = 240
    canvas.height = 135
    const ctx = canvas.getContext('2d')
    const hue = [348, 221, 167, 26, 263, 189, 315, 198, 84, 252][id]
    const sky = ctx.createLinearGradient(0, 0, 0, 110)
    sky.addColorStop(0, 'hsl(' + hue + ' 74% 40%)')
    sky.addColorStop(1, 'hsl(' + (hue + 45) + ' 98% 82%)')
    ctx.fillStyle = sky
    ctx.fillRect(0, 0, 240, 135)
    ctx.fillStyle = '#fff5cb'
    ctx.beginPath()
    ctx.arc(45 + ((id * 71) % 150), 44 + ((id * 17) % 28), 16 + (id % 3) * 5, 0, Math.PI * 2)
    ctx.fill()
    for (let i = 0; i < 3; i++) {
      ctx.fillStyle = 'hsl(' + (hue + 12) + ' 55% ' + (40 - i * 13) + '% / 80%)'
      for (let x = 0; x < 240; x++) {
        const t = x / 20 + i * 9 + Number(id) * 21
        const y = 72 + 19 * i + 14 * Math.sin(t * 0.7) + 7 * Math.cos(t * 1.5) + 3 * Math.sin(t * 5)
        ctx.fillRect(x, y, 1, 135)
      }
    }
    const blob = await new Promise((resolve) => canvas.toBlob(resolve, 'image/jpeg', 0.91))
    return blob.arrayBuffer()
  }

  window.__TAURI_INTERNALS__ = {
    async invoke(op, args) {
      switch (op) {
        case 'snapshot':
          return structuredClone(summary)
        case 'configure':
          summary.prefs = args.settings
          return false
        case 'bridge_status':
          return audit
        case 'bridge_blocker':
          return null
        case 'connection_report':
          return {
            audit,
            originalVersion: '2026.09.01',
            auto: true,
            network: true,
            hosts: 'local',
            managed: true,
            direct: true,
            aliasDirect: true,
            blocker: null,
          }
        case 'codec_status':
          return { items, automatic: true, running: false }
        case 'route_info':
          return { via: null }
        case 'log_page':
          return { rows: [], total: 0 }
        case 'sources':
          return { groups, domains }
        case 'library':
          return {
            total,
            items: args.query.taskList
              ? [...media.slice(cached.length), ...media.slice(0, cached.length)]
              : media,
          }
        case 'get_cover':
          return cover(args.id)
        default:
          throw Error('Unexpected request: ' + op)
      }
    },
  }
}

const browser = await chromium.launch({ channel: 'msedge', headless: true })
try {
  for (const language of ['zh-CN', 'en']) {
    const page = await browser.newPage({
      viewport: { width: 1280, height: 890 },
      deviceScaleFactor: 1.5,
      locale: language,
      timezoneId: 'Asia/Shanghai',
      reducedMotion: 'reduce',
    })
    page.setDefaultTimeout(8000)
    const errors = []
    page.on('pageerror', (e) => errors.push(e.message))
    await page.route('**/*', (route) => {
      const url = new URL(route.request().url())
      if (url.origin !== 'https://vrcue.test') return route.abort()
      return route.fulfill({
        path: path.join('apps/desktop/dist', url.pathname === '/' ? 'index.html' : url.pathname),
      })
    })
    await page.addInitScript(installDemo, { language, version })
    await page.goto('https://vrcue.test/')
    const labels = JSON.parse(fs.readFileSync('locales/' + language + '/ui.json', 'utf8'))
    const dir = path.join('docs/screenshots', language)
    fs.mkdirSync(dir, { recursive: true })
    // Keep each pair at the same aspect ratio and finish on complete rows.
    const settingsHeight = language === 'en' ? 964 : 914
    for (const [name, ready] of Object.entries(views)) {
      if (name === 'cache') await page.setViewportSize({ width: 1280, height: 916 })
      if (name === 'diagnostics') {
        await page.setViewportSize({ width: 1280, height: settingsHeight })
        await page.getByRole('button', { name: labels['common.theme'], exact: true }).click()
      }
      const tab = page.locator('nav').getByRole('button', { name: labels['nav.' + name], exact: true })
      await tab.click()
      await page.mouse.move(0, 0)
      await page.locator(ready).first().waitFor()
      if (name === 'cache') await page.locator('.entry .thumb img').nth(9).waitFor()
      if (name === 'overview')
        await page.waitForFunction(() => {
          const lines = [...document.querySelectorAll('.plot polyline')]
          return (
            lines.length === 2 &&
            lines.every((line) => line.points.length === 60 && line.getBBox().height > 10)
          )
        })
      await page.evaluate(() => document.fonts.ready)
      await page.waitForFunction(() =>
        [...document.images].every((img) => img.complete && img.naturalWidth),
      )
      const data = await page.evaluate(() => ({
        lang: document.documentElement.lang,
        path: document.querySelector('.cachepath span').textContent,
        fields: [...document.querySelectorAll('input')].map((e) => e.value),
        text: document.body.innerText,
        notice: document.querySelector('.notice:popover-open')?.innerText,
        overflow: document.querySelector('.head').scrollWidth > innerWidth,
      }))
      assert.equal(data.lang, language)
      assert.equal(data.path, '')
      assert.doesNotMatch(
        [data.text, ...data.fields].join(' '),
        /[a-z]:[\\/]|\\\\|\b(?:undefined|NaN)\b/i,
      )
      assert(!data.notice && !data.overflow, data.notice)
      assert.deepEqual(errors, [])
      await page.screenshot({ path: path.join(dir, name + '.png'), animations: 'disabled' })
      console.log(language, name)
    }
    await page.close()
  }
} finally {
  await browser.close()
}
