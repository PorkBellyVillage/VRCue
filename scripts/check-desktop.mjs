// Native end-to-end checks for the packaged app. Only the spawned WebView2 instance
// receives a loopback debugging port. Each run gets an isolated portable root.
import { spawn, execFileSync } from 'node:child_process'
import { createServer } from 'node:http'
import { once } from 'node:events'
import { setTimeout as delay } from 'node:timers/promises'
import path from 'node:path'
import fs from 'node:fs'
import assert from 'node:assert/strict'
import { chromium } from 'playwright-core'
import { unzipSync } from 'fflate'
import { createHash } from 'node:crypto'
import { DatabaseSync } from 'node:sqlite'
import { checkMotion, checkEnglish, prepareLocale } from './qa/interface.mjs'
import { createQaWorkspace } from './qa/workspace.mjs'

if (process.platform !== 'win32') throw Error('Requires Windows with WebView2')
const check = execFileSync('tasklist.exe', ['/fi', 'imagename eq VRCue.exe', '/fo', 'csv', '/nh'], {
  encoding: 'utf8',
  windowsHide: true,
})
if (check.toLowerCase().includes('vrcue.exe'))
  throw Error('VRCue is already in use. Run the isolated check when the app is closed.')
const dir = createQaWorkspace('desktop')
console.log('Test root:', dir)
const exe = path.join(dir, 'VRCue.exe')
const version = JSON.parse(fs.readFileSync('apps/desktop/src-tauri/tauri.conf.json', 'utf8')).version
const release = path.resolve('out', 'VRCue-' + version + '-windows-x64.zip')
const zip = fs.readFileSync(release)
const hash = (data) => createHash('sha256').update(data).digest('hex')
assert.equal(hash(zip), fs.readFileSync(release + '.sha256', 'utf8').split(' ')[0])
const distributed = unzipSync(zip)
for (const [name, data] of Object.entries(distributed)) {
  assert(
    /^VRCue\/(?:Tools\/|Licenses\/|Extensions\/YouTube\/)?[^\/\\:]+$/.test(name) && !name.includes('..'),
    'Unexpected ZIP path',
  )
  const output = path.join(dir, name.slice('VRCue/'.length))
  fs.mkdirSync(path.dirname(output), { recursive: true })
  fs.writeFileSync(output, data)
}
assert.equal(hash(fs.readFileSync(exe)), hash(fs.readFileSync('target/release/VRCue.exe')))
// Seed a 0.1.0-style profile without the new language field. Keep the fixture
// completely independent of real VRChat logs and system proxies.
// A real journal from a previous session, including several retries of one title.
const logFolder = path.join(dir, 'Logs')
fs.mkdirSync(logFolder)
const stamp = Date.now()
const day = new Date(stamp - new Date().getTimezoneOffset() * 60000).toISOString().slice(0, 10)
const retries = Array.from({ length: 6 }, (_, index) =>
  JSON.stringify({
    id: 'retry-' + index,
    ts: stamp - (6 - index) * 5000,
    level: 'ERROR',
    area: 'download',
    message: '7004469a · YouTube 需要登录或身份验证。',
    event: { key: 'youtube_auth', args: ['7004469a'] },
  }),
)
retries.push(
  JSON.stringify({
    id: 'port-warning',
    ts: stamp,
    level: 'WARN',
    area: 'playback',
    message: 'Port unavailable',
    event: { key: 'server_fallback', args: ['17860', '10048'] },
  }),
)
fs.writeFileSync(path.join(logFolder, 'vrcue-' + day + '_0000.log'), retries.join('\n') + '\n')
const dataFolder = path.join(dir, 'Data')
fs.mkdirSync(dataFolder)
// Native decoder discovery is read-only in QA, including the tray-first path.
fs.writeFileSync(path.join(dataFolder, 'CodecAutoInstall.disabled'), '', { flag: 'wx' })
const db = new DatabaseSync(path.join(dataFolder, 'VRCue.sqlite3'))
db.exec(fs.readFileSync('crates/vrcue-core/migrations/001_initial.sql', 'utf8'))
db.exec('PRAGMA user_version=1')
db.prepare("INSERT INTO config VALUES ('prefs',?)").run(
  JSON.stringify({ watch: false, proxy: 'direct', checkUpdates: false }),
)
db.prepare("INSERT INTO config VALUES ('youtubeExtensionAllowed','true')").run()
db.close()
const sample = path.join(dir, 'local.mp4')
if (!fs.existsSync(sample))
  execFileSync(
    'ffmpeg.exe',
    [
      '-hide_banner',
      '-loglevel',
      'error',
      '-nostdin',
      '-f',
      'lavfi',
      '-i',
      'testsrc2=size=864x486:rate=24',
      '-t',
      '8',
      '-an',
      '-threads',
      '3',
      '-c:v',
      'libx264',
      '-pix_fmt',
      'yuv420p',
      '-movflags',
      '+faststart',
      sample,
    ],
    { windowsHide: true },
  )
const data = fs.readFileSync(sample)
const serve = createServer((req, res) => {
  const [, low, high] = req.headers.range?.match(/^bytes=(\d+)-(\d*)$/) || []
  const a = Number(low || 0),
    b = Number(high || data.length - 1)
  if (b >= data.length || a > b) {
    res.writeHead(416)
    res.end()
    return
  }
  const headers = {
    'Content-Type': 'video/mp4',
    'Accept-Ranges': 'bytes',
    ETag: '"test-v1"',
    'Content-Length': b - a + 1,
  }
  if (low) headers['Content-Range'] = 'bytes ' + a + '-' + b + '/' + data.length
  res.writeHead(low ? 206 : 200, headers)
  res.end(data.subarray(a, b + 1))
})
serve.listen(0, '127.0.0.1')
await once(serve, 'listening')
const blank = createServer()
blank.listen(0, '127.0.0.1')
await once(blank, 'listening')
const debug = blank.address().port
await new Promise((r) => blank.close(r))
const url = 'http://127.0.0.1:' + serve.address().port + '/clip.mp4?token=DO-NOT-LOG'
const remote = 'http://127.0.0.1:' + debug
const trayFirst = process.argv.includes('--tray')
// The WebView2 debug transport requires the logged-in Windows profile.
// Give this disposable portable directory an explicit opt-out BEFORE
// launching, and keep the sign-in and app browser folders isolated.
const disabledPlan = path.join(dataFolder, 'Connection.json')
fs.writeFileSync(
  disabledPlan,
  JSON.stringify({
    root: dir,
    target: path.join(process.env.USERPROFILE, 'AppData/LocalLow/VRChat/VRChat/Tools/yt-dlp.exe'),
    auto: false,
    network: false,
    image: '',
    owned: { added: [], created: false },
    mapping: null,
  }),
  { flag: 'wx' },
)
assert.equal(JSON.parse(fs.readFileSync(disabledPlan, 'utf8')).auto, false)
const proc = spawn(exe, trayFirst ? ['--tray'] : [], {
  cwd: dir,
  windowsHide: true,
  env: {
    ...process.env,
    WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS:
      '--remote-debugging-port=' + debug + ' --remote-debugging-address=127.0.0.1',
  },
})
let page, browser, debugState
const shot = async (n) => {
  await delay(400)
  await page.screenshot({ path: path.join(dir, n + '.png'), animations: 'disabled' })
}
const errors = []
async function until(fn, ms = 12000) {
  const max = Date.now() + ms
  do {
    const v = await fn()
    if (v) return v
    await delay(150)
  } while (Date.now() < max)
  throw Error('Timed out waiting for ' + String(fn).slice(0, 160))
}
async function connectWindow() {
  await until(async () => {
    if (proc.exitCode !== null) throw Error('App closed ' + proc.exitCode)
    try {
      const list = await fetch(remote + '/json/list', { signal: AbortSignal.timeout(1100) }).then((r) =>
        r.json(),
      )
      debugState = list.map((t) => [t.type, t.url?.split('/').slice(0, 3).join('/')])
      return list.some((t) => t.url?.includes('tauri.localhost'))
    } catch (e) {
      debugState = e.cause?.code || e.message
      return false
    }
  }, 20000)
  browser = await chromium.connectOverCDP(remote, { timeout: 10000 })
  page = await until(() =>
    browser
      .contexts()
      .flatMap((c) => c.pages())
      .find((p) => p.url().includes('tauri.localhost')),
  )
  page.on('pageerror', (e) => {
    errors.push(e.message)
    console.error('UI error', e.message)
  })
  page.on('console', (m) => {
    if (['warning', 'error'].includes(m.type())) console.log(m.type(), m.text().slice(0, 210))
  })
  page.setDefaultTimeout(7500)
  // This fixture intentionally disables integration. Dismiss only its
  // diagnostic reminder, leaving update and confirmation dialogs under test.
  const reminder = page.getByRole('dialog', { name: /必需检查未通过|required checks? failed/ })
  await page.addLocatorHandler(reminder, () =>
    reminder.getByRole('button', { name: /稍后处理|Remind me later/ }).click(),
  )
  await page.waitForSelector('.summary')
}
try {
  if (trayFirst) {
    await until(() => {
      if (proc.exitCode !== null) throw Error('Tray process exited prematurely')
      const logs = path.join(dir, 'Logs')
      if (!fs.existsSync(logs)) return false
      return fs
        .readdirSync(logs)
        .some(
          (f) =>
            f.endsWith('.log') &&
            fs.readFileSync(path.join(logs, f), 'utf8').includes('"key":"listening"'),
        )
    })
    await delay(800)
    assert(!fs.existsSync(path.join(dir, 'Runtime', 'WebView2')), 'WebView2 should be lazy')
    const privateBytes = Number(
      execFileSync(
        'powershell.exe',
        ['-Command', '(Get-Process -Id ' + proc.pid + ').PrivateMemorySize64'],
        { encoding: 'utf8', windowsHide: true },
      ).trim(),
    )
    if (Number.isFinite(privateBytes)) console.log('Tray-only startup private bytes', privateBytes)
    const open = spawn(exe, [], { cwd: dir, windowsHide: true })
    if (open.exitCode === null) await Promise.race([once(open, 'exit'), delay(5000)])
    if (open.exitCode === null) {
      open.kill()
      throw Error('Duplicate instance did not exit')
    }
    assert.equal(open.exitCode, 0)
    console.log('PASS tray-only startup and single-instance activation')
  }
  await connectWindow()
  if (trayFirst) {
    for (const clicks of [1, 4, 1]) {
      await browser.close()
      execFileSync(
        'powershell.exe',
        ['-File', 'scripts/qa/reopen-tray.ps1', String(proc.pid), exe, String(clicks)],
        { windowsHide: true, timeout: 12000 },
      )
      await connectWindow()
      await page.locator('nav button').nth(1).click()
      await page.locator('nav button[aria-pressed=true]:nth-child(2)').waitFor()
      await page.locator('nav button').first().click()
      await page.waitForSelector('.summary')
      console.log('PASS close and reopen via tray, clicks:', clicks)
    }
  }
  const click = async (selector) => page.locator(selector).first().click()
  const byName = async (name) => page.getByRole('button', { name, exact: true }).first().click()
  const nav = async (i) => {
    await click('nav button:nth-child(' + i + ')')
    await delay(420)
  }
  const measureIcons = () =>
    JSON.parse(
      execFileSync(
        'powershell.exe',
        ['-File', 'scripts/qa/check-icons.ps1', '-ApplicationId', String(proc.pid)],
        { encoding: 'utf8', windowsHide: true },
      )
        .trim()
        .split(/\r?\n/)
        .at(-1),
    )
  const icons = measureIcons()
  console.log('Window icon metrics', icons)
  assert.equal(icons.caption, Math.round((16 * icons.dpi) / 96))
  assert.equal(icons.taskbar, Math.round((24 * icons.dpi) / 96))
  assert.notEqual(icons.captionExact, false, 'Caption image differs from the native ICO frame')
  assert.notEqual(icons.taskbarExact, false, 'Taskbar image differs from the native ICO frame')
  const controls = { page, shot, nav, byName, measureIcons, dir }
  await prepareLocale(controls)
  await page.locator('button.alerts span').waitFor()
  assert.equal(await page.locator('button.alerts').innerText(), '2')
  await page.locator('button.alerts').click()
  await page.locator('.incidents b').waitFor()
  assert.equal(await page.locator('.incidents li').count(), 2)
  await page.getByRole('dialog', { name: '最近提醒' }).waitFor()
  assert.match(await page.locator('.incidents li.caution').innerText(), /17860/)
  assert.equal(await page.locator('.incidents b').innerText(), '6 次')
  await shot('alerts')
  await page.locator('.alert-tabs button').last().click()
  assert.equal(await page.locator('.incidents li').count(), 1)
  await byName('查看警告日志')
  await page.locator('.lineup.entry').first().waitFor()
  assert.equal(await page.locator('.lineup.entry').count(), 1)
  await page.locator('button.alerts').click()
  await page.locator('.alert-tabs button').nth(1).click()
  await byName('YouTube 登录设置')
  await page.locator('dialog').waitFor({ state: 'detached' })
  await page.locator('#youtube-login').waitFor()
  const hostExe = path.join(dir, 'Tools', 'VRCueBrowser.exe')
  const extensionOrigin =
    'chrome-extension://' +
    fs.readFileSync(path.join(dir, 'Extensions', 'YouTube', 'id.txt'), 'utf8').trim() +
    '/'
  const native = (request, origin = extensionOrigin) => {
    const bytes = Buffer.from(JSON.stringify(request)),
      size = Buffer.alloc(4)
    size.writeUInt32LE(bytes.length)
    const result = execFileSync(hostExe, [origin], {
      input: Buffer.concat([size, bytes]),
      windowsHide: true,
      timeout: 10000,
    })
    assert.equal(result.readUInt32LE(), result.length - 4)
    return JSON.parse(result.subarray(4))
  }
  assert.equal(
    native(
      { cookies: '.youtube.com\tTRUE\t/\tTRUE\t0\tSID\tfixture-extension', connect: true },
      'chrome-extension://wrong/',
    ).ok,
    false,
  )
  const linked = native({
    cookies: '.youtube.com\tTRUE\t/\tTRUE\t0\tSID\tfixture-extension',
    connect: true,
  })
  assert.equal(linked.ok, true)
  assert.equal(
    native({
      cookies: '.youtube.com\tTRUE\t/\tTRUE\t0\tSID\tfixture-rotated',
      connection: linked.connection,
    }).ok,
    true,
  )
  await page.getByText('浏览器插件已连接，自动同步中').waitFor()
  const statusLine = await page.locator('.login-status').evaluate((el) => ({
    text: el.lastElementChild.getBoundingClientRect().y,
    icon: el.firstElementChild.getBoundingClientRect().y,
  }))
  assert(Math.abs(statusLine.text - statusLine.icon) < 7)
  await page.locator('#youtube-login').getByText('移除下载授权', { exact: true }).click()
  await page.locator('dialog .danger').click()
  await page.locator('dialog').waitFor({ state: 'detached' })
  assert.equal(
    native({ cookies: '.youtube.com\tTRUE\t/\tTRUE\t0\tSID\tlate', connection: linked.connection }).ok,
    false,
  )
  console.log('PASS native extension transport, origin rejection, automatic update and revocation')
  assert.equal(await page.locator('footer .version').innerText(), 'v' + version)
  const loginBox = page.locator('#youtube-login')
  await loginBox.getByRole('button', { name: '选择登录方式' }).click()
  assert.equal(await page.locator('dialog .methods button').count(), 3)
  await shot('youtube-methods')
  assert(
    await page.locator('dialog').evaluate((el) => el.scrollWidth <= el.clientWidth),
    'Login method dialog overflows',
  )
  await page.locator('dialog .methods button').nth(1).click()
  await page
    .getByText(/请关闭 WebView2 远程调试/)
    .first()
    .waitFor({ timeout: 5000 })
  assert(!fs.existsSync(path.join(dir, 'Data', 'YouTubeWebView')))
  await page.locator('dialog .methods button').nth(2).click()
  const manual = page.locator('dialog').filter({ has: page.locator('textarea') })
  await shot('youtube-import')
  await manual.locator('textarea').fill('bad input')
  await manual.locator('button.primary').click()
  assert.match(await manual.locator('[role="alert"]').innerText(), /Netscape/)
  await manual.locator('summary').click()
  await manual.getByText('从自己的浏览器获取 Cookie').waitFor()
  await manual.locator('textarea').fill('Cookie: SID=local-fixture; PREF=demo')
  await manual.locator('button.primary').click()
  await manual.waitFor({ state: 'detached' })
  await loginBox.getByRole('switch').waitFor()
  assert.equal(await loginBox.getByRole('switch').getAttribute('aria-checked'), 'false')
  await loginBox.getByText('移除下载授权', { exact: true }).click()
  await page.locator('dialog .danger').click()
  await page.locator('dialog').waitFor({ state: 'detached' })
  await loginBox.getByRole('switch').waitFor({ state: 'detached' })
  assert(!fs.readFileSync(path.join(dataFolder, 'VRCue.sqlite3')).includes('local-fixture'))
  console.log('PASS isolated paste import, validation, opt-in and removal')
  await loginBox.getByRole('button', { name: '选择登录方式' }).click()
  await page.locator('dialog .methods button').first().click()
  assert.equal(await page.locator('dialog .steps li').count(), 3)
  await shot('youtube-extension')
  await page.locator('dialog button[aria-label="关闭"]').click()
  await page.locator('dialog').waitFor({ state: 'detached' })
  assert(!fs.existsSync(path.join(dir, 'Data', 'YouTube')))
  assert(!fs.existsSync(path.join(dir, 'Tools', 'Firefox')))
  console.log('PASS footer version, three sign-in methods, debugging guard and manual import')
  assert.equal(await page.locator('button.alerts').innerText(), '')
  await page.locator('button.alerts').click()
  await page.locator('.alert-tabs button').nth(1).click()
  await byName('查看错误日志')
  await page.locator('.lineup.entry').first().waitFor()
  assert.equal(await page.locator('.lineup.entry').count(), 6)
  await nav(1)
  console.log(
    'PASS grouped errors and warnings, level filtering, unread counter, sign-in and filtered log shortcuts',
  )
  await shot('home')
  await checkMotion(controls)
  await byName('添加缓存')
  await page.locator('dialog input').first().fill(url)
  await page.locator('dialog input').nth(1).fill('Night Drive · VRCue')
  await byName('加入队列')
  await page.locator('.entry .state').filter({ hasText: '已缓存' }).first().waitFor()
  await until(() => fs.readdirSync(path.join(dir, 'Data', 'Covers')).length > 0)
  await shot('cached')
  const hoverRow = page.locator('.grid.entry').first()
  await page.mouse.move(8, 8)
  await delay(240)
  const stable = await hoverRow.boundingBox()
  await hoverRow.hover()
  const transition = await hoverRow.evaluate((n) =>
    n.getAnimations().some((a) => a.transitionProperty === 'background-color'),
  )
  assert(transition, 'No row background transition')
  await delay(220)
  assert.equal((await hoverRow.boundingBox()).y, stable.y)
  const arrow = hoverRow.locator('.actions button:last-child svg')
  assert.notEqual(await arrow.evaluate((el) => getComputedStyle(el).transform), 'none')
  await page.mouse.move(8, 8)
  await delay(240)
  assert.equal(await arrow.evaluate((el) => getComputedStyle(el).transform), 'none')
  console.log('PASS cache row hover, fixed hit area and exit transition')
  await nav(3)
  await page.getByText('DuDuFit', { exact: true }).first().click()
  await page.locator('input[aria-label="选择 api.dudufit.dance"]').waitFor()
  await page.locator('nav button').first().click()
  await page.locator('.scale i').first().waitFor({ state: 'attached' })
  const fills = await page
    .locator('.scale i')
    .first()
    .evaluate((n) => n.getAnimations().map((a) => a.effect.getTiming().duration))
  assert(fills.includes(660), 'Expected animated cache usage')
  await page.locator('nav button').nth(2).click()
  await page.locator('.blocks').waitFor({ state: 'attached' })
  const reveals = await page
    .locator('.folder')
    .evaluate((n) => n.getAnimations({ subtree: true }).map((a) => a.effect.getTiming().duration))
  assert(reveals.includes(450), 'Expected animated folder grid')
  await nav(1)
  console.log('PASS DuDuFit source group and prototype cache/folder motion')
  await nav(2)
  await click('.entry .item')
  await click('.launch')
  await page.waitForFunction(() => document.querySelector('video')?.currentTime > 0.08)
  await shot('preview')
  await page.keyboard.press('Escape')
  await nav(3)
  await click('.pending button')
  await byName('添加域名')
  await page.locator('dialog textarea').fill('demo.example.test\nextra.example.test')
  await byName('确定')
  await page.locator('input[aria-label="选择 demo.example.test"]').waitFor()
  await click('input[aria-label="选择 127.0.0.1"]')
  await click('input[aria-label="选择 demo.example.test"]')
  await click('button[aria-label="批量规则"]')
  await page.getByRole('option', { name: '7 天', exact: true }).click()
  await until(async () => (await page.getByText('独立规则 · 7 天').count()) === 2)
  const dismiss = page.locator('button[aria-label="关闭提示"]')
  if (await dismiss.isVisible()) await dismiss.click()
  await page.locator('main').evaluate((main) => (main.scrollTop = 0))
  await click('button[aria-label="批量移动"]')
  await shot('sources')
  await click('[role=option]:last-child')
  await page.locator('dialog input').fill('Studio')
  await byName('确定')
  await until(() =>
    fs
      .readdirSync(path.join(dir, 'Cache'))
      .some(
        (name) =>
          /^Group-[a-f0-9]{32}$/.test(name) &&
          fs.readdirSync(path.join(dir, 'Cache', name, 'Temporary')).length === 1,
      ),
  )
  assert.equal(await page.locator('.domain').count(), 2)
  await nav(4)
  await page.locator('.lineup.entry').first().waitFor()
  if (await dismiss.isVisible()) await dismiss.click()
  await shot('log-index')
  await page.keyboard.press('Control+f')
  assert.equal(await page.evaluate(() => document.activeElement?.getAttribute('aria-label')), '搜索日志')
  await page.locator('input[aria-label=搜索日志]').fill('缓存')
  await delay(440)
  await click('.entry input')
  await shot('logs')
  await click('.export button.primary')
  await until(
    () => fs.existsSync(path.join(dir, 'Exports')) && fs.readdirSync(path.join(dir, 'Exports')).length,
  )
  const logs = fs.readFileSync(path.join(dir, 'Logs', fs.readdirSync(path.join(dir, 'Logs'))[0]), 'utf8')
  assert(!logs.includes('DO-NOT-LOG'))
  const exported = fs.readFileSync(
    path.join(dir, 'Exports', fs.readdirSync(path.join(dir, 'Exports'))[0]),
    'utf8',
  )
  assert.equal(exported.trim().split('\n').length, 1)
  assert(exported.includes('缓存'))
  await click('button[aria-label="导出格式"]')
  await page.getByRole('option', { name: 'JSONL', exact: true }).click()
  await page.keyboard.press('Control+e')
  const name = await until(() =>
    fs.readdirSync(path.join(dir, 'Exports')).find((p) => p.endsWith('.jsonl')),
  )
  const row = JSON.parse(fs.readFileSync(path.join(dir, 'Exports', name), 'utf8').trim())
  assert(exported.includes(row.message))
  assert(!JSON.stringify(row).includes('DO-NOT-LOG'))
  await nav(6)
  assert(await page.locator('#youtube-login').isVisible())
  await click('button[aria-label="切换明暗"]')
  await until(() => page.locator('button[aria-label="切换明暗"]').isEnabled())
  await delay(350)
  assert.equal(await page.getByText('有未保存的更改').count(), 0)
  await byName('深色')
  await click('button[aria-label="使用系统强调色"]')
  await page.waitForFunction(() =>
    /^#[0-9a-f]{6}$/i.test(document.documentElement.style.getPropertyValue('--windows-accent')),
  )
  await click('button[aria-label="使用系统强调色"]')
  await byName('增加同时下载数')
  await byName('保存设置')
  await until(() => page.locator('button[aria-label="切换明暗"]').isEnabled())
  await shot('settings')
  await page.locator('.service .badge').click()
  const diag = page.getByRole('region', { name: '接入诊断' })
  await diag.getByRole('switch', { name: '自动维护接入' }).waitFor()
  await diag.getByRole('switch', { name: '维护本机直连' }).waitFor()
  const codecs = diag.getByRole('region', { name: '播放解码器' })
  await codecs.getByRole('switch', { name: '启动时自动补装', checked: false }).waitFor()
  const checkCodecs = codecs.getByRole('button', { name: '检测解码器' })
  await checkCodecs.waitFor()
  assert.deepEqual(await codecs.locator('dt').allTextContents(), [
    'VP9',
    'AV1',
    'H.265 / HEVC',
    'AC-3 / Dolby Digital',
    'MPEG-2',
    'Ogg Vorbis',
    'H.264 / AVC',
    'AAC',
  ])
  await checkCodecs.click()
  await checkCodecs.waitFor()
  await codecs.locator('dl').scrollIntoViewIfNeeded()
  await shot('diagnostics')
  assert.equal(await page.locator('dialog').count(), 0)
  await nav(6)
  await diag.waitFor({ state: 'hidden' })
  await byName('查看播放日志')
  await page.locator('button[aria-label="日志模块"]').filter({ hasText: '播放' }).waitFor()
  await click('button[aria-label="重置筛选"]')
  await nav(4)
  if (await dismiss.isVisible()) await dismiss.click()
  await shot('logs-dark')
  await nav(1)
  await shot('home-dark')
  await checkEnglish(controls)
  const devtools = await page.context().newCDPSession(page)
  await devtools.send('Emulation.setDeviceMetricsOverride', {
    width: 880,
    height: 590,
    deviceScaleFactor: 1,
    mobile: false,
  })
  for (const lang of ['en', 'zh-CN']) {
    if (lang === 'zh-CN') {
      await nav(6)
      await click('.language .trigger')
      await page.getByRole('option', { name: '简体中文', exact: true }).click()
      await byName('保存设置')
      await page.locator('button[aria-label="切换明暗"]:enabled').waitFor()
    }
    for (const [index, name] of [
      'home',
      'cache',
      'sources',
      'logs',
      'diagnostics',
      'settings',
    ].entries()) {
      await nav(index + 1)
      await shot((lang === 'en' ? 'en-' : '') + 'narrow-' + name)
      const dimensions = await page.evaluate(() => [
        Math.max(document.documentElement.scrollWidth, document.querySelector('main').scrollWidth),
        innerWidth,
      ])
      assert(dimensions[0] <= dimensions[1], name + ' overflows ' + dimensions.join('/'))
    }
  }
  await devtools.send('Emulation.clearDeviceMetricsOverride')
  await devtools.detach()
  await nav(2)
  const library = () => page.evaluate(() => window.__TAURI_INTERNALS__.invoke('library', { query: {} }))
  const original = await library()
  assert.equal(original.total, 1)
  const file = path.resolve(dir, 'Cache', original.items[0].relative)
  assert(file.startsWith(path.resolve(dir, 'Cache') + path.sep))
  assert.equal(hash(fs.readFileSync(file)), hash(data))
  fs.unlinkSync(file)
  await byName('清理失效缓存')
  await byName('确认清理')
  await until(async () => (await library()).total === 0)
  await page.evaluate(async (source) => {
    for (const title of ['A', 'B']) {
      await window.__TAURI_INTERNALS__.invoke('add_video', {
        url: source.replace('clip.mp4', title + '.mp4'),
        title,
        policy: 24,
      })
    }
  }, url)
  await until(async () => {
    const { items } = await library()
    return items.length === 2 && items.every((m) => m.status === 'complete' && !m.busy && !m.active)
  })
  await until(() => fs.readdirSync(path.join(dir, 'Data', 'Covers')).length === 2)
  await byName('管理缓存')
  await page.getByLabel('全选本页').check()
  await until(async () => (await page.locator('.entry input:checked').count()) === 2)
  await shot('manage-cache')
  await byName('删除所选')
  await byName('确认删除')
  await until(async () => (await library()).total === 0)
  await byName('完成')
  await nav(1)
  console.log('PASS missing media reconciliation and multi-select delete in packaged app')
  if (process.argv.includes('--manifests')) {
    const { checkSegmented } = await import('./qa/segmented.mjs')
    await checkSegmented(controls, sample, until)
  }
  assert.deepEqual(errors, [])
  assert(fs.existsSync(path.join(dir, 'Runtime', 'WebView2')))
  assert(fs.existsSync(path.join(dir, 'Data', 'VRCue.sqlite3')))
  console.log(
    'PASS unpacked ZIP, playback, covers, group batch rules and moves, TXT/JSONL shortcuts, themes, diagnostic filter and narrow UI',
  )
} catch (e) {
  if (!page) console.log('WebView startup status', debugState)
  if (page) {
    await shot('failure').catch(() => {})
    console.error(
      (
        await page
          .locator('body')
          .innerText({ timeout: 1500 })
          .catch(() => '')
      ).slice(0, 700),
    )
  }
  throw e
} finally {
  if (page)
    await page
      .evaluate(() => {
        window.__TAURI_INTERNALS__?.invoke('quit')
      })
      .catch(() => {})
  await browser?.close().catch(() => {})
  if (proc.exitCode === null) await Promise.race([once(proc, 'exit'), delay(2000)])
  if (proc.exitCode === null) proc.kill()
  serve.closeAllConnections()
  serve.close()
}
