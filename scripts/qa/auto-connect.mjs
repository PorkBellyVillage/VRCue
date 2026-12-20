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

const hash = (p) => createHash('sha256').update(fs.readFileSync(p)).digest('hex')
const signed = process.env.VRCUE_SIGNED_FIXTURE
assert(signed && fs.existsSync(signed))
const qa = path.resolve('target/qa')
fs.mkdirSync(qa, { recursive: true })
const root = fs.mkdtempSync(path.join(qa, 'connection-'))
const profile = path.join(root, 'profile')
const target = path.join(profile, 'AppData/LocalLow/VRChat/VRChat/Tools/yt-dlp.exe')
const data = path.join(root, 'Data')
const exe = path.join(root, 'VRCue.exe')
const bridge = path.join(root, 'Tools/VRCueBridge.exe')
const host = path.join(root, 'Tools/VRCueHost.exe')
const plan = path.join(data, 'Connection.json')
const env = { ...process.env, USERPROFILE: profile }
const packages = [exe, bridge, host]
const version = '0.3.6'
const old = path.resolve('out/VRCue-' + version + '-windows-x64.zip')
assert.equal(hash(old), '700ac0dd5039a867012471aae374dcf8619ecd0205a0bdc9476d5389aca16737')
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
const list = () =>
  execFileSync('tasklist.exe', ['/fi', 'imagename eq VRCue.exe', '/fo', 'csv', '/nh'], {
    encoding: 'utf8',
    windowsHide: true,
  }).toLowerCase()
assert(!list().includes('vrcue.exe'), 'Close all instances first')
for (const dir of [path.dirname(target), path.dirname(bridge), data])
  fs.mkdirSync(dir, { recursive: true })
assert(target.startsWith(root + path.sep) && !fs.existsSync(target))
fs.writeFileSync(path.join(data, 'CodecAutoInstall.disabled'), '', { flag: 'wx' })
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
  for (const f of packages) fs.copyFileSync(path.resolve('target/release', path.basename(f)), f)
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
  }
}
function verify() {
  assert.equal(hash(backup), hash(signed))
  assert.equal(hash(target), hash(bridge))
  assert.equal(prefs().auto, true)
  assert.equal(prefs().network, false)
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
verify()
assert(!log().includes('"auto_review"'))
console.log('PASS automatic 0.3.6 upgrade in place, backup and maintenance preserved')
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
installNew()
await launch(() => log().includes('"auto_connected"'))
verify()
console.log('PASS automatic first run with verified original, no network consent')
runBridge('restore')
assert.equal(hash(target), hash(signed))
