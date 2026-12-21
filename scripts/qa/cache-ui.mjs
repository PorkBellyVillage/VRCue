// Run against npm run build. All IPC and requests are local fixtures, including hosts configuration.
import { chromium } from 'playwright-core'
import assert from 'node:assert/strict'
import path from 'node:path'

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
    let cancel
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
            return
          case 'bridge_change':
          case 'bridge_status':
            return audit
          case 'connection_report':
            return {
              audit,
              hosts: location.search === '?conflict' ? 'conflict' : 'missing',
              auto: true,
              network: false,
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
  await page.evaluate(() => document.dispatchEvent(new Event('visibilitychange')))
  await page.waitForTimeout(1200)
  assert.equal(await page.evaluate(() => window.calls.filter(([op]) => op === 'snapshot').length), 1)
  await page.evaluate(() => window.releaseSnapshot())
  await page.locator('dialog').waitFor()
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
  assert.deepEqual(await page.evaluate(() => window.calls.filter(([op]) => op === 'bridge_change')), [
    ['bridge_change', { enable: true, auto: true, network: true }],
  ])
  await page.locator('.badge').click()
  await page.locator('main dl').waitFor()
  assert.equal(await page.locator('dialog').count(), 0)
  assert.equal(await page.locator('nav [aria-pressed=true]').innerText(), '接入诊断')
  await click('视频源')
  await page.locator('.policy + .domains').waitFor()
  await page.locator('.disclosure').click()
  await page.locator('.details .spread').waitFor()
  await page.locator('.disclosure').click()
  await page.locator('.details .spread').waitFor({ state: 'detached' })
  await click('缓存文件')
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
  await page.goto('https://vrcue.test/?conflict')
  await click('自动配置并开始')
  await page.locator('main dl').waitFor()
  assert.equal(await page.evaluate(() => window.calls.some(([op]) => op === 'bridge_change')), false)
  await page.goto('https://vrcue.test/?en')
  await click('Skip direct playback')
  await page.locator('dialog').waitFor({ state: 'detached' })
  assert.equal(await page.evaluate(() => window.calls.some(([op]) => op === 'bridge_change')), false)
  await click('Diagnostics')
  await page.locator('main dl').waitFor()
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
