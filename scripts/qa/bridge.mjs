// Isolated Windows integration test. The real game directory supplies only the
// signed resolver and, optionally, the fingerprinted legacy migration fixture.
// All children see a disposable USERPROFILE. Network tests require an explicit --public or --public-playback.
import fs from 'node:fs'
import path from 'node:path'
import { execFile, execFileSync, spawn } from 'node:child_process'
import { createHash } from 'node:crypto'
import { createServer } from 'node:http'
import { once } from 'node:events'
import { setTimeout as delay } from 'node:timers/promises'
import { promisify } from 'node:util'
import { DatabaseSync } from 'node:sqlite'
import assert from 'node:assert/strict'
import { createQaWorkspace, desktopFixture } from './workspace.mjs'

const invoke = promisify(execFile)
const playSample = process.argv.includes('--public-playback')
const field = playSample || process.argv.includes('--public')
const hash = (file) => createHash('sha256').update(fs.readFileSync(file)).digest('hex')
const legacy = '77ed2d572b9676d86b6b3c67048c637a7814778a40b581018ebb5805b10d0f79'
const source = path.resolve('target/release')
const root = createQaWorkspace('bridge')
const low = process.argv.includes('--low-integrity')
// A fresh sibling of the real game directory receives the real Windows
// LocalLow label by inheritance. Never change ACLs on existing files.
const parent = low ? fs.realpathSync(path.join(process.env.USERPROFILE, 'AppData/LocalLow')) : root
const profile = low ? fs.mkdtempSync(path.join(parent, 'VRCue-QA-')) : path.join(root, 'profile')
if (low) {
  assert.equal(path.dirname(fs.realpathSync(profile)), parent)
  assert(/^VRCue-QA-[a-zA-Z0-9]{6}$/.test(path.basename(profile)))
  process.on('exit', () => {
    // Only the disposable profile we created, never VRChat or its parent.
    if (
      fs.existsSync(profile) &&
      fs.realpathSync(profile) === profile &&
      path.dirname(profile) === parent &&
      /^VRCue-QA-[a-zA-Z0-9]{6}$/.test(path.basename(profile))
    ) {
      fs.rmSync(profile, { recursive: true, maxRetries: 3, retryDelay: 150 })
    }
  })
}
const relative = 'AppData/LocalLow/VRChat/VRChat/Tools'
const live = path.join(process.env.USERPROFILE, relative)
const tools = path.join(profile, relative)
const app = path.join(root, 'VRCue 便携')
const installed = path.join(tools, 'yt-dlp.exe')
const backup = installed + '.bkp'
const portable = path.join(app, 'Tools')
const bridge = path.join(portable, 'VRCueBridge.exe')
const host = path.join(portable, 'VRCueHost.exe')
const desktop = path.join(app, 'VRCue.exe')
const env = { ...process.env, USERPROFILE: profile }
assert.equal(process.platform, 'win32')
const desktopSource = desktopFixture()
assert(
  !fs.existsSync(tools) &&
    path.isAbsolute(profile) &&
    path.dirname(profile) === parent &&
    tools.startsWith(profile + path.sep) &&
    live !== tools,
)
console.log('Fixture', root)
fs.mkdirSync(tools, { recursive: true })
assert.equal(fs.realpathSync(tools), tools)
fs.mkdirSync(portable, { recursive: true })
for (const dest of [bridge, host]) fs.copyFileSync(path.join(source, path.basename(dest)), dest)
fs.copyFileSync(desktopSource, desktop)
const old = [path.join(live, 'yt-dlp.exe'), path.join(live, 'VRCue', 'legacy-' + legacy + '.bin')].find(
  (f) => fs.existsSync(f) && hash(f) === legacy,
)
const trusted = process.env.VRCUE_SIGNED_FIXTURE || path.join(live, 'yt-dlp.exe.bkp')
fs.copyFileSync(trusted, backup)
const initial = hash(backup)
fs.copyFileSync(old || backup, installed)
const options = { env, windowsHide: true, cwd: app, timeout: field ? 90000 : 30000 }
const run = async (exe, args) => (await invoke(exe, args, options)).stdout.trim()
const control = async (action) => JSON.parse(await run(bridge, [action]))
const liveStatus = async () => await control('status')
assert.equal((await liveStatus()).verified, true, 'No signed VRChat yt-dlp original')
if (old) {
  fs.chmodSync(installed, 0o444)
  assert.equal((await liveStatus()).state, 'legacy')
}
assert.equal((await control('install')).state, 'active')
assert.equal(hash(backup), initial)
assert.equal(hash(installed), hash(bridge))
assert.equal((await liveStatus()).readOnly, true)
assert.equal((await control('install')).readOnly, true)
assert.throws(() => fs.closeSync(fs.openSync(installed, 'r+')), { code: /^(EPERM|EACCES)$/ })
assert.equal(hash(installed), hash(bridge))
if (low) {
  const labels = execFileSync('icacls.exe', [installed], { encoding: 'utf8', windowsHide: true })
  assert(labels.includes('(NW)'), 'Missing mandatory label on the protected bridge')
}
if (old) assert.equal(hash(path.join(tools, 'VRCue', 'legacy-' + legacy + '.bin')), legacy)
const version = await run(installed, ['--version'])
assert.match(version, /^\d{4}\.\d{2}\.\d{2}/)
const getArgs = (url) => [
  '--no-cache-dir',
  '-f',
  '(mp4/best)[height<=?1080][height>=?64][width>=?64][protocol^=http]',
  '--get-url',
  url,
]
console.log('PASS signed migration, fallback and preserved backup', version)
const buffer = Buffer.alloc(4 * 1024 * 1024 + 53)
for (let i = 0; i < buffer.length; i++) buffer[i] = i % 251
let unblock
const behind = new Promise((resolve) => {
  unblock = resolve
})
let delivered = 0
let requests = 0
let pageReads = 0
let release
const gate = new Promise((resolve) => {
  release = resolve
})
const server = createServer(async (req, res) => {
  const requestUrl = new URL(req.url, 'http://127.0.0.1')
  if (requestUrl.pathname === '/landing') {
    if (req.method === 'GET') {
      pageReads++
      await delay(350)
    }
    const page =
      '<html><head><title>Local fixture</title></head><body><video controls src="http://cdn.example.test/property.mp4"></video></body></html>'
    res.writeHead(200, { 'Content-Type': 'text/html', 'Content-Length': Buffer.byteLength(page) })
    res.end(page)
    return
  }
  const range = req.headers.range?.match(/^bytes=(\d+)-(\d*)$/)
  const a = Number(range?.[1] || 0),
    b = Number(range?.[2] || buffer.length - 1)
  const headers = {
    'Accept-Ranges': 'bytes',
    'Content-Type': 'video/mp4',
    'Content-Length': b - a + 1,
    ETag: '"original-v1"',
  }
  const direct = requestUrl.pathname.startsWith('/original')
  if (range) headers['Content-Range'] = 'bytes ' + a + '-' + b + '/' + buffer.length
  if (req.method !== 'HEAD' && !direct) {
    requests++
    if (a > 0) await (req.url.includes('/midflight') ? behind : gate)
    if (res.destroyed) return
    delivered += b - a + 1
  }
  res.writeHead(range ? 206 : 200, headers)
  res.end(buffer.subarray(a, b + 1))
})
server.listen(0, '127.0.0.1')
await once(server, 'listening')
const port = server.address().port
// Use a normal-looking entry so the bridge attempts IPC even with the
// desktop stopped. Only the test resolver receives this mock HTTP proxy.
const fallbackInput = 'http://unseen.example.test/original.mp4'
const throughMock = async (exe, flags = []) => {
  const mock = 'http://127.0.0.1:' + port
  const isolated = Object.fromEntries(
    Object.entries(env).filter(([k]) => !/^(http|https|no|all)_proxy$/i.test(k)),
  )
  const result = await invoke(exe, [...getArgs(fallbackInput), ...flags], {
    ...options,
    env: { ...isolated, HTTP_PROXY: mock, HTTPS_PROXY: mock, NO_PROXY: '127.0.0.1' },
  })
  return result.stdout.trim()
}
const data = path.join(app, 'Data')
fs.mkdirSync(data)
// Never allow this isolated tray to maintain the real user's proxy list.
fs.writeFileSync(path.join(data, 'Welcome.pending'), '', { flag: 'wx' })
fs.writeFileSync(path.join(data, 'CodecAutoInstall.disabled'), '', { flag: 'wx' })
const db = new DatabaseSync(path.join(data, 'VRCue.sqlite3'))
db.exec(fs.readFileSync('crates/vrcue-core/migrations/001_initial.sql', 'utf8'))
db.exec('PRAGMA user_version=1')
db.prepare("INSERT INTO config VALUES ('prefs',?)").run(
  JSON.stringify({
    watch: false,
    checkUpdates: false,
    preload: true,
    proxy: field ? 'system' : 'manual',
    host: '127.0.0.1',
    port,
    threads: 3,
    jobs: 2,
    mediaPort: 17861,
    httpProxy: true,
  }),
)
db.close()
let ui
const until = async (fn, ms = 12000) => {
  const end = Date.now() + ms
  while (Date.now() < end) {
    if (await fn()) return
    await delay(100)
  }
  throw Error('Condition timed out: ' + String(fn).slice(0, 120))
}
const start = async () => {
  ui = spawn(desktop, ['--tray'], { env, cwd: app, windowsHide: true, stdio: 'ignore' })
  const logs = path.join(app, 'Logs')
  await until(() => {
    assert.equal(ui.exitCode, null)
    return (
      fs.existsSync(logs) &&
      fs
        .readdirSync(logs)
        .some(
          (f) =>
            f.endsWith('.log') &&
            fs.readFileSync(path.join(logs, f), 'utf8').includes('"key":"listening"'),
        )
    )
  })
  await delay(800)
  assert.equal(ui.exitCode, null)
}
const stop = async () => {
  if (ui && ui.exitCode === null && ui.signalCode === null) {
    const exited = once(ui, 'exit')
    ui.kill()
    await exited
  }
  fixtureProcess(desktop, true)
}
const fixtureProcess = (exe, stop = false) => {
  assert(exe.startsWith(root + path.sep) && [host, desktop].includes(exe))
  const cmd =
    '$service=Get-Process -Name $env:VRCUE_FIXTURE_NAME -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $env:VRCUE_FIXTURE_EXE }; ' +
    (stop
      ? 'if($service){ Stop-Process -InputObject $service -ErrorAction Stop; $service.WaitForExit(6000) }'
      : 'if($service){$service.Id}') +
    '; exit 0'
  return execFileSync('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', cmd], {
    env: { ...env, VRCUE_FIXTURE_NAME: path.basename(exe, '.exe'), VRCUE_FIXTURE_EXE: exe },
    windowsHide: true,
    encoding: 'utf8',
  }).trim()
}
const fixtureHost = (stop) => fixtureProcess(host, stop)
const checkTray = async () => {
  await until(() => fixtureProcess(desktop))
  const id = fixtureProcess(desktop)
  assert.match(id, /^\d+$/, 'expected a single tray process')
  assert(!fs.existsSync(path.join(app, 'Runtime', 'WebView2')), 'Playback opened the main WebView')
  execFileSync(
    'powershell.exe',
    ['-NoProfile', '-NonInteractive', '-File', 'scripts/qa/reopen-tray.ps1', id, desktop, '0'],
    { windowsHide: true, timeout: 12000 },
  )
  return id
}
const local = async (raw) => {
  const link = await run(installed, getArgs(raw)).catch((e) => {
    throw Error('Resolver exited with code ' + e.code)
  })
  assert(
    /^http:\/\/127\.0\.0\.1:\d+\/media\/[a-f0-9]{32}\/video\.mp4$/.test(link),
    'Resolver returned the original result, no local URL',
  )
  return link
}
const read = async (link, range) => {
  const response = await fetch(link, {
    signal: AbortSignal.timeout(14000),
    headers: range ? { Range: range } : {},
  })
  assert.equal(response.status, range ? 206 : 200)
  return Buffer.from(await response.arrayBuffer())
}
try {
  const direct = 'http://127.0.0.1:' + port + '/original.mp4'
  const original = path.join(tools, 'VRCue', 'original-' + initial + '.exe')
  const baseline = await run(original, getArgs(direct))
  assert.equal(baseline, direct)
  assert.equal(await run(installed, getArgs(direct)), baseline)
  await assert.rejects(run(bridge, ['check']))
  let background
  if (!field) {
    assert.equal(await throughMock(original), fallbackInput)
    assert.equal(await throughMock(installed, ['--exp-allow', 'unseen.example.test']), fallbackInput)
    assert.equal(fixtureHost(), '', 'diagnostics and nonlocal requests must not launch the host')
    assert.equal(fixtureProcess(desktop), '', 'diagnostics and nonlocal requests must not open the tray')
    const started = Date.now()
    const cold = await Promise.all(
      Array.from({ length: 6 }, () => local('http://unseen.example.test/original-cold.mp4')),
    )
    assert.equal(new Set(cold).size, 6)
    console.log('First concurrent playback URLs returned in', Date.now() - started, 'ms')
    assert(Date.now() - started < 12000, 'resolver output stayed open after the request finished')
    assert.equal((await fetch(cold[0], { method: 'HEAD' })).status, 200)
    assert((await read(cold[0], 'bytes=0-8191')).equals(buffer.subarray(0, 8192)))
    background = fixtureHost()
    assert.match(background, /^\d+$/)
    const tray = await checkTray()
    await run(desktop, ['--tray'])
    assert.equal(await checkTray(), tray)
    console.log('PASS concurrent playback started one worker and one tray icon without a main window')
  } else {
    await start()
  }
  assert.match(await run(bridge, ['check']), /OK$/)
  console.log(low ? 'PASS local handshake from LocalLow' : 'PASS local handshake')
  const worker = fixtureHost()
  assert.match(worker, /^\d+$/)
  if (background) assert.equal(worker, background, 'desktop should attach to the playback worker')
  if (playSample) {
    // Opt in to a single public Blender Foundation sample with a hard size cap.
    const entry = 'https://www.youtube.com/watch?v=aqz-KE-bpKQ'
    const sample = await local(entry)
    const probe = await fetch(sample, {
      method: 'HEAD',
      redirect: 'error',
      signal: AbortSignal.timeout(6000),
    })
    const length = Number(probe.headers.get('Content-Length'))
    assert(
      probe.status === 200 && length > 65536 && length <= 48 * 1024 * 1024,
      'Expected a finite sample under 48 MiB',
    )
    const getPart = async (link, range) => {
      const response = await fetch(link, {
        redirect: 'manual',
        signal: AbortSignal.timeout(120000),
        headers: { Range: range },
      })
      assert.equal(response.status, 206)
      return Buffer.from(await response.arrayBuffer())
    }
    const before = Date.now()
    const prefix = await getPart(sample, 'bytes=0-65535')
    assert.equal(prefix.length, 65536)
    assert.equal(prefix.toString('ascii', 4, 8), 'ftyp')
    console.log(
      'PASS public YouTube sample first 64 KiB from local player in',
      Date.now() - before,
      'ms, total bytes',
      length,
    )
    const suffix = await getPart(sample, 'bytes=-65536')
    const rootCache = path.join(app, 'Cache')
    const files = () =>
      fs
        .readdirSync(rootCache, { recursive: true })
        .map((f) => path.join(rootCache, f))
        .filter((f) => f.endsWith('.mp4'))
    await until(() => files().length === 1, 120000)
    const file = files()[0]
    assert.equal(fs.statSync(file).size, length)
    const stored = fs.readFileSync(file)
    assert(prefix.equals(stored.subarray(0, prefix.length)))
    assert(suffix.equals(stored.subarray(-suffix.length)))
    await invoke(
      'ffmpeg.exe',
      [
        '-v',
        'error',
        '-nostdin',
        '-protocol_whitelist',
        'file',
        '-i',
        file,
        '-t',
        '1',
        '-map',
        '0:v:0',
        '-map',
        '0:a:0',
        '-f',
        'null',
        'NUL',
      ],
      { windowsHide: true, timeout: 18000 },
    )
    const after = Date.now()
    const replay = await local('https://youtu.be/aqz-KE-bpKQ')
    const copy = await getPart(replay, 'bytes=0-')
    assert(copy.equals(stored))
    const events = fs
      .readdirSync(path.join(app, 'Logs'))
      .filter((f) => f.endsWith('.log'))
      .flatMap((f) =>
        fs
          .readFileSync(path.join(app, 'Logs', f), 'utf8')
          .trim()
          .split('\n')
          .map((l) => JSON.parse(l).event?.key),
      )
    assert.equal(events.filter((k) => k === 'download').length, 1)
    assert.equal(events.filter((k) => k === 'complete').length, 1)
    console.log(
      'PASS public YouTube first second decodes with audio and video, suffix and full replay match one cached copy, replay elapsed',
      Date.now() - after,
      'ms',
    )
  } else if (field) {
    // Anonymous metadata only. Never print a signed URL or start a full media GET.
    for (const [name, entry] of [
      ['PyPyDance', 'http://api.pypy.dance/video?id=3851'],
      ['WannaDance', 'http://api.udon.dance/Api/Songs/play?id=43'],
      ['YouTube', 'https://www.youtube.com/watch?v=aqz-KE-bpKQ'],
    ]) {
      try {
        const link = await run(installed, getArgs(entry))
        const u = new URL(link)
        if (u.hostname !== '127.0.0.1') {
          console.log(name, 'original fallback', u.hostname)
          continue
        }
        const meta = await fetch(link, { method: 'HEAD', signal: AbortSignal.timeout(6000) })
        console.log(
          name,
          'local',
          meta.status,
          meta.headers.get('Content-Type'),
          meta.headers.get('Content-Length'),
        )
      } catch (e) {
        const auth = /sign in|login required|confirm your age/i.test(e.stderr || '')
        console.log(name, 'resolver code', e.code, auth ? 'authentication required' : 'not available')
      }
    }
  } else {
    const restricted = ['--exp-allow', 'unseen.example.test', '--wild-allow', '.example.test']
    assert.equal(await throughMock(installed, restricted), fallbackInput)
    console.log('PASS restricted requests keep the original result')
    const raw = 'http://unseen.example.test/media?id=101&token=DO-NOT-LOG'
    const links = await Promise.all(Array.from({ length: 8 }, () => local(raw)))
    assert.equal(new Set(links).size, 8)
    const [one, two] = links
    assert.equal(requests, 0)
    assert.equal((await fetch(one, { method: 'HEAD' })).status, 200)
    assert.equal(requests, 0)
    const segment = await read(one, 'bytes=0-65535')
    assert(segment.equals(buffer.subarray(0, 65536)))
    assert(delivered > 0 && delivered < buffer.length)
    const stream = read(two)
    await stop()
    assert.equal(fixtureHost(), worker)
    release()
    assert((await stream).equals(buffer))
    assert((await read(one, 'bytes=-47')).equals(buffer.subarray(-47)))
    assert.equal(delivered, buffer.length)
    console.log('PASS desktop crash during transfer, seek and exact byte count', delivered)
    const combined = await run(installed, ['--version'])
    assert.equal(version, combined)
    assert.match(await run(bridge, ['check']), /OK$/)
    assert((await read(await local(raw))).equals(buffer))
    assert.equal(fixtureHost(), worker)
    await checkTray()
    console.log('PASS new requests restore the tray and reuse the detached worker')
    assert.equal(fixtureHost(), worker)
    assert((await read(await local(raw))).equals(buffer))
    assert.equal(delivered, buffer.length)
    for (const entry of [
      'http://api.pypy.dance/video?id=4321',
      'http://api.udon.dance/Api/Songs/play?node=cn&id=43',
      'http://bili.example.test/resolve?id=70',
    ]) {
      const before = delivered
      const url = await local(entry)
      assert((await read(url)).equals(buffer))
      assert.equal(delivered - before, buffer.length)
      const repeat = entry.replace('node=cn&', '')
      assert((await read(await local(repeat))).equals(buffer))
      assert.equal(delivered - before, buffer.length)
    }
    for (const f of fs.readdirSync(path.join(app, 'Logs')).filter((f) => f.endsWith('.log'))) {
      assert(!fs.readFileSync(path.join(app, 'Logs', f), 'utf8').includes('DO-NOT-LOG'))
    }
    console.log(
      'PASS process reattachment, unknown source, PyPyDance, WannaDance, generic resolver and cached replay',
    )
    // The signed generic extractor must use the selected mock proxy too.
    // Four concurrent resolver processes should generate just one HTML GET.
    const beforePage = delivered
    const pageLinks = await Promise.all(
      Array.from({ length: 4 }, () => local('http://unseen.example.test/landing')),
    )
    assert.equal(pageReads, 1)
    assert.equal(new Set(pageLinks).size, 4)
    assert.equal(delivered, beforePage)
    const copies = await Promise.all(pageLinks.map((url) => read(url)))
    for (const copy of copies) assert(copy.equals(buffer))
    assert.equal(delivered - beforePage, buffer.length)
    console.log(
      'PASS four concurrent page requests use one signed extraction through the configured proxy and a single media download',
    )
    const qLog = path.join(path.dirname(tools), 'output_log_001.txt')
    const tracks = Array.from({ length: 12 }, (_, i) => ({
      url: 'http://queue.example.test/song-' + i + '.mp4',
      title: 'Title ' + i,
    }))
    const first = delivered
    const wave = '[VideoQueue] ' + JSON.stringify(tracks) + '\n[PyPyDanceQueue] [{"songNum":4321}]\n'
    fs.writeFileSync(qLog, wave + wave)
    await until(() => delivered >= first + tracks.length * buffer.length, 30000)
    fs.appendFileSync(qLog, wave)
    await delay(2400)
    const restrictedReplay = await run(installed, [
      ...getArgs(tracks[10].url),
      '--exp-allow',
      'queue.example.test,127.0.0.1',
    ])
    assert.equal(new URL(restrictedReplay).hostname, '127.0.0.1')
    assert((await read(restrictedReplay)).equals(buffer))
    assert.equal(delivered - first, tracks.length * buffer.length)
    console.log(
      'PASS 12 queued videos, mixed-source duplicates and restricted replay, downloaded exactly once per video',
    )
    const beforeDance = delivered
    const additions = [5663, 2145, 8956, 2949]
      .map(
        (n) =>
          '2026.01.01 00:11:22 Debug      -  <color=#3EFF00>[VideoQueueManager] [21:24:43] : AddVideoQueueItem: danceId = ' +
          n +
          ', player = ignored</color>\n',
      )
      .join('')
    fs.appendFileSync(qLog, additions + additions)
    await until(() => delivered >= beforeDance + 4 * buffer.length, 30000)
    assert(
      (await read(await local('http://api.udon.dance/Api/Songs/play?node=nya&id=2145'))).equals(buffer),
    )
    assert.equal(delivered - beforeDance, 4 * buffer.length)
    console.log('PASS WannaDance queued before playback, duplicate adds and mirror share a download')
    const genericStart = delivered
    const generic =
      [
        '[AnyWorld] [Media] Queue updated: {"items":[{"url":"http://unseen.example.test/media-aa.mp4"}]}',
        '[场景] 添加到播放列表: http://unseen.example.test/media-bb.mp4',
        '[Chat] [Queue] http://unseen.example.test/ignored.mp4',
      ].join('\n') + '\n'
    fs.appendFileSync(qLog, generic + generic)
    await until(() => delivered >= genericStart + 2 * buffer.length, 30000)
    assert((await read(await local('http://unseen.example.test/media-aa.mp4'))).equals(buffer))
    assert.equal(delivered - genericStart, 2 * buffer.length)
    console.log('PASS cross-world queue formats, deduplication and ignored chat')
    const beforePartial = delivered
    const pending = await local('http://unseen.example.test/midflight')
    assert((await read(pending, 'bytes=0-2047')).equals(buffer.subarray(0, 2048)))
    assert(delivered - beforePartial > 0 && delivered - beforePartial < buffer.length)
    const beforeCrash = delivered
    fixtureHost(true)
    await until(() => {
      const active = fixtureHost()
      return active && active !== worker
    }, 18000)
    await delay(350)
    assert((await read(one, 'bytes=12-512')).equals(buffer.subarray(12, 513)))
    assert.equal(delivered, beforeCrash)
    console.log('PASS tray worker restart and encrypted session recovery at the original playback URL')
    unblock()
    assert((await read(pending)).equals(buffer))
    assert.equal(delivered - beforePartial, buffer.length)
    console.log('PASS partial recovery skips the committed block', delivered - beforePartial)
    await stop()
    await until(() => !fixtureHost(), 11000)
    console.log('PASS detached host exits after transfer without waiting for issued links to expire')
    assert.equal(await run(installed, ['--version']), version)
    const activation = path.join(profile, 'AppData/Local/VRCue/Playback.json')
    const consent = fs.readFileSync(activation)
    fs.writeFileSync(activation, '{}')
    assert.equal(await throughMock(installed), fallbackInput)
    fs.writeFileSync(activation, consent)
    fs.renameSync(host, host + '.offline')
    try {
      fs.copyFileSync(bridge, host)
      assert.equal(await throughMock(installed), fallbackInput)
      assert.equal(fixtureHost(), '')
      fs.unlinkSync(host)
    } finally {
      fs.renameSync(host + '.offline', host)
    }
    assert.equal((await liveStatus()).readOnly, true)
    console.log('PASS signed fallback when activation is missing or the worker changed')
    const saved = path.join(tools, 'VRCue', 'bridge-' + hash(installed) + '.json')
    const binding = fs.readFileSync(saved)
    fs.writeFileSync(saved, '{}')
    assert.equal(await run(installed, ['--version']), version)
    fs.writeFileSync(saved, binding)
    fs.renameSync(original, original + '.temp')
    try {
      assert.equal(await run(installed, ['--version']), version)
    } finally {
      fs.renameSync(original + '.temp', original)
    }
    console.log('PASS fallback with only the original signed .bkp available')
    assert.equal((await control('restore')).state, 'original')
    assert(!fs.existsSync(activation))
    assert.equal((await liveStatus()).readOnly, false)
    fs.closeSync(fs.openSync(installed, 'r+'))
    assert.equal(hash(installed), initial)
    assert.equal(hash(backup), initial)
    assert.equal((await control('install')).state, 'active')
    // Simulate an updater that explicitly clears the attribute in this fixture.
    fs.chmodSync(installed, 0o666)
    fs.copyFileSync(backup, installed)
    assert.equal((await liveStatus()).state, 'original')
    assert.equal(hash(installed), initial)
    assert.equal((await control('install')).state, 'active')
    assert.equal((await control('restore')).state, 'original')
    assert.equal((await liveStatus()).readOnly, false)
    fs.closeSync(fs.openSync(installed, 'r+'))
    assert.equal(hash(installed), initial)
    console.log('PASS signed update, explicit reconnect, recovery and byte-identical restore')
  }
} finally {
  release()
  unblock()
  await stop()
  fixtureHost(true)
  server.closeAllConnections()
  server.close()
}
