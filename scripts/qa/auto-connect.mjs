// Isolated release checks. Every process sees a fresh USERPROFILE and no
// permission to change network settings. Supply a signed official test fixture.
import assert from 'node:assert/strict'
import fs from 'node:fs'
import path from 'node:path'
import { spawn, execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { once } from 'node:events'
import { setTimeout as wait } from 'node:timers/promises'
import { DatabaseSync } from 'node:sqlite'
import { unzipSync } from 'fflate'
import { createQaWorkspace, desktopFixture } from './workspace.mjs'

const hash = (p) => createHash('sha256').update(fs.readFileSync(p)).digest('hex')
const signed = process.env.VRCUE_SIGNED_FIXTURE
assert(signed && fs.existsSync(signed))
const root = createQaWorkspace('connection')
const profile = path.join(root, 'profile')
const target = path.join(profile, 'AppData/LocalLow/VRChat/VRChat/Tools/yt-dlp.exe')
const data = path.join(root, 'Data')
const exe = path.join(root, 'VRCue.exe')
const bridge = path.join(root, 'Tools/VRCueBridge.exe')
const host = path.join(root, 'Tools/VRCueHost.exe')
const plan = path.join(data, 'Connection.json')
const activation = path.join(profile, 'AppData/Local/VRCue/Playback.json')
const env = { ...process.env, USERPROFILE: profile }
const packages = [exe, bridge, host]
const version = '0.3.15'
const old = path.resolve('out/VRCue-' + version + '-windows-x64.zip')
assert.equal(hash(old), '3f388a9c34b9c77a125719915aac4496ba087761af5817f53eaf90048fa3989c')
const archive = unzipSync(fs.readFileSync(old))
const logs = path.join(root, 'Logs')
const log = () =>
  fs.existsSync(logs)
    ? fs
        .readdirSync(logs)
        .filter((f) => f.endsWith('.log'))
        .map((f) => fs.readFileSync(path.join(logs, f), 'utf8'))
        .join('')
    : ''
const runBridge = (cmd) => JSON.parse(execFileSync(bridge, [cmd], { env, windowsHide: true }))
const prefs = () => JSON.parse(fs.readFileSync(plan, 'utf8'))
const backup = path.join(path.dirname(target), 'VRCue', 'original-' + hash(signed) + '.exe')
const desktopSource = desktopFixture()
for (const dir of [path.dirname(target), path.dirname(bridge), data])
  fs.mkdirSync(dir, { recursive: true })
assert(target.startsWith(root + path.sep) && !fs.existsSync(target))
fs.writeFileSync(path.join(data, 'CodecAutoInstall.disabled'), '', { flag: 'wx' })
fs.writeFileSync(path.join(data, 'Welcome.pending'), '', { flag: 'wx' })
fs.copyFileSync(signed, target)
const db = new DatabaseSync(path.join(data, 'VRCue.sqlite3'))
db.exec(fs.readFileSync('crates/vrcue-core/migrations/001_initial.sql', 'utf8'))
db.exec('PRAGMA user_version=1')
db.prepare("INSERT INTO config VALUES ('prefs',?)").run(
  JSON.stringify({
    language: 'en',
    watch: false,
    proxy: 'direct',
    tray: true,
    mediaPort: 28756,
    checkUpdates: false,
  }),
)
db.close()
function installNew() {
  for (const f of packages)
    fs.copyFileSync(f === exe ? desktopSource : path.resolve('target/release', path.basename(f)), f)
}
async function launch(check) {
  const ui = spawn(exe, ['--tray'], { env, cwd: root, windowsHide: true, stdio: 'ignore' })
  try {
    for (let i = 0; i < 80; i++) {
      await wait(180)
      assert.equal(ui.exitCode, null, 'App exited early')
      if (check()) return
    }
    throw Error('Timed out waiting for ' + check.toString())
  } finally {
    if (ui.exitCode === null) {
      const done = once(ui, 'exit')
      ui.kill()
      await done
    }
    await wait(1800)
    // A detached worker may still be flushing the database after the desktop exits.
    for (let i = 0; i < 60; i++) {
      try {
        fs.closeSync(fs.openSync(host, 'r+'))
        break
      } catch (e) {
        if (!['EPERM', 'EACCES', 'EBUSY'].includes(e.code)) throw e
        await wait(150)
      }
    }
  }
}
function verify(network) {
  assert.equal(hash(backup), hash(signed))
  assert.equal(hash(target), hash(bridge))
  assert.equal(prefs().auto, true)
  assert.equal(prefs().network, network)
  assert.equal(prefs().image, hash(bridge))
  assert.equal(runBridge('status').readOnly, true)
}
console.log('Test root:', root)
for (const f of packages)
  fs.writeFileSync(f, archive['VRCue/' + path.relative(root, f).split(path.sep).join('/')])
assert.equal(runBridge('status').state, 'original')
runBridge('install')
fs.writeFileSync(
  plan,
  JSON.stringify({
    root,
    target,
    image: hash(bridge),
    auto: true,
    network: false,
    owned: { added: [], created: false },
    mapping: null,
  }),
)
installNew()
assert.notEqual(hash(target), hash(bridge))
await launch(() => log().includes('"auto_upgraded"'))
verify(false)
assert(!log().includes('"auto_review"'))
console.log('PASS automatic upgrade in place, backup and maintenance preserved')
// A worker-only upgrade leaves the protected resolver byte-for-byte identical.
// Simulate its stale activation record, including the pre-tray schema.
const approved = JSON.parse(fs.readFileSync(activation, 'utf8'))
assert.equal(approved.host, hash(host))
assert.equal(approved.desktop, hash(exe))
const installedAt = fs.statSync(target).mtimeMs
fs.writeFileSync(activation, JSON.stringify({ root, bridge: hash(bridge), host: '0'.repeat(64) }))
await launch(() => JSON.parse(fs.readFileSync(activation, 'utf8')).host === approved.host)
assert.deepEqual(JSON.parse(fs.readFileSync(activation, 'utf8')), approved)
assert.equal(fs.statSync(target).mtimeMs, installedAt)
verify(false)
console.log('PASS stale worker and missing desktop fingerprints repaired without replacing the resolver')
runBridge('restore')
assert.equal(hash(target), hash(signed))
assert.equal(prefs().auto, false)
const attempts = log().match(/"startup"/g)?.length || 0
await launch(
  () => (log().match(/"startup"/g)?.length || 0) > attempts && fs.existsSync(plan) && !prefs().auto,
)
assert.equal(hash(target), hash(signed))
assert.equal(prefs().auto, false)
console.log('PASS explicit restore survives restart')
fs.renameSync(plan, plan + '.disabled')
fs.copyFileSync(host, bridge)
await launch(() => log().includes('"auto_package"'))
assert.equal(hash(target), hash(signed))
assert(!fs.existsSync(plan))
console.log('PASS mismatched release companion refused')
fs.copyFileSync(path.resolve('target/release/VRCueBridge.exe'), bridge)
const initial = runBridge('diagnose')
assert(initial.auto && initial.network)
// A short-lived loopback ping provides only the process name the watcher observes.
const mockGame = path.join(root, 'VRChat.exe')
fs.copyFileSync(path.join(process.env.SystemRoot, 'System32/ping.exe'), mockGame)
const game = spawn(mockGame, ['-n', '7', '127.0.0.1'], { env, windowsHide: true, stdio: 'ignore' })
await once(game, 'spawn')
let waited = false
await launch(() => {
  if (game.exitCode === null) {
    assert.equal(hash(target), hash(signed))
    if (fs.existsSync(plan)) {
      assert(prefs().auto && prefs().network && !prefs().image)
      waited = true
    }
    return false
  }
  return log().includes('"auto_connected"')
})
assert(waited, 'expected a persisted pending first run while the game was running')
verify(true)
console.log('PASS first run waits in the tray, then connects after game exit without a file change')
runBridge('restore')
assert.equal(hash(target), hash(signed))
