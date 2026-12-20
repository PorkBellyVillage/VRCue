import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { createHash } from 'node:crypto'
import { zipSync, unzipSync } from 'fflate'
import assert from 'node:assert/strict'
import { notices } from './licenses.mjs'

process.chdir(fileURLToPath(new URL('../..', import.meta.url)))
const read = (file) => fs.readFileSync(file)
const json = (file) => JSON.parse(read(file).toString('utf8'))
const sha = (bytes) => createHash('sha256').update(bytes).digest('hex')
const version = json('apps/desktop/src-tauri/tauri.conf.json').version
assert.match(version, /^\d+\.\d+\.\d+$/)
assert.equal(json('apps/desktop/package.json').version, version)
assert.equal(
  read('Cargo.toml')
    .toString()
    .match(/^version\s*=\s*"([^"]+)"/m)?.[1],
  version,
)
// A ZIP-only build cannot accidentally boot a second cache/connection profile.
const archiveOnly = process.argv.includes('--archive-only')
const target = process.argv.includes('--versioned') ? 'out/VRCue-' + version : 'out/VRCue'
const files = new Map()
const text = (data) => Buffer.from('\ufeff' + data.replace(/\r?\n/g, '\r\n'), 'utf8')
function verifyExe(bytes) {
  for (const encoding of ['utf8', 'utf16le']) {
    assert(!bytes.includes(process.cwd(), 0, encoding), 'Build path in EXE. Run the release build.')
  }
  assert.equal(bytes.subarray(0, 2).toString(), 'MZ', 'Invalid Windows executable')
  const pe = bytes.readUInt32LE(60)
  assert.equal(bytes.readUInt32LE(pe), 0x4550, 'Invalid PE signature')
  assert.equal(bytes.readUInt16LE(pe + 4), 0x8664, 'Expected x86-64 build')
}
function verifyIconResources(exe, ico) {
  // Check PE resources separately from the copy embedded for the tray.
  const pe = exe.readUInt32LE(60)
  const sections = exe.readUInt16LE(pe + 6)
  const first = pe + 24 + exe.readUInt16LE(pe + 20)
  for (let i = 0; i < sections; i++) {
    const pos = first + i * 40
    if (exe.toString('ascii', pos, pos + 6) !== '.rsrc\0') continue
    const start = exe.readUInt32LE(pos + 20)
    const resources = exe.subarray(start, start + exe.readUInt32LE(pos + 16))
    const count = ico.readUInt16LE(4)
    for (let frame = 0; frame < count; frame++) {
      const row = 6 + frame * 16
      const off = ico.readUInt32LE(row + 12)
      const png = ico.subarray(off, off + ico.readUInt32LE(row + 8))
      assert(resources.includes(png), 'Missing EXE icon at ' + (ico[row] || 256) + ' px')
    }
    console.log('Verified all ' + count + ' Windows icon frames in EXE resources')
    return
  }
  throw Error('Missing Windows resource section')
}

for (const file of [
  'manifest.json',
  'id.txt',
  'background.js',
  'popup.html',
  'popup.js',
  'popup.css',
  'icon.png',
]) {
  files.set('Extensions/YouTube/' + file, read('extensions/youtube/' + file))
}
const exe = read('target/release/VRCue.exe')
verifyExe(exe)
verifyIconResources(exe, read('apps/desktop/src-tauri/icons/icon.ico'))
files.set('VRCue.exe', exe)
// Open the integrated sign-in window through the single running app.
files.set('Test-YouTube.cmd', Buffer.from('@echo off\r\nstart "" "%~dp0VRCue.exe" --youtube-window\r\n'))
for (const name of ['VRCueBridge.exe', 'VRCueHost.exe', 'VRCueBrowser.exe']) {
  const component = read(path.join('target/release', name))
  verifyExe(component)
  files.set('Tools/' + name, component)
}
assert(
  exe.includes(sha(files.get('Tools/VRCueBridge.exe'))),
  'Rebuild with node scripts/release/build.mjs to bind the packaged resolver',
)
for (const tool of json('scripts/release/tools.lock.json')) {
  const bytes = read(path.join('target/portable-tools', tool.extract || tool.name))
  assert.equal(sha(bytes), tool.extractedSha256 || tool.sha256, tool.output + ' failed validation')
  if (tool.output.endsWith('.exe')) verifyExe(bytes)
  files.set(tool.output, bytes)
}
for (const [source, name] of [
  ['docs/portable.txt', '使用说明.txt'],
  ['docs/portable.en.txt', 'Readme.txt'],
]) {
  const guide = read(source).toString('utf8')
  assert(guide.startsWith('VRCue ' + version + ' '), 'Update the version in ' + source)
  files.set(name, text(guide))
}
files.set('Licenses/README.md', read('docs/third-party.md'))
files.set('Licenses/dependencies.txt', text(notices()))
files.set(
  'Checksums.sha256',
  Buffer.from([...files].map(([name, data]) => sha(data) + '  ' + name + '\n').join('')),
)

// Build from this map only. A second release must never collect someone's
// database, exported logs or cache, even when out/VRCue is already in use.
const allowed = read('scripts/release/portable-files.txt').toString('utf8').trim().split(/\r?\n/)
assert.deepEqual(
  [...files.keys()].sort(),
  allowed.sort(),
  'Check compatibility with the portable updater',
)
const archive = Object.create(null)
for (const [name, data] of files) {
  assert(!path.isAbsolute(name) && !name.split('/').includes('..'))
  const dest = path.join(target, name)
  if (!archiveOnly) {
    fs.mkdirSync(path.dirname(dest), { recursive: true })
    if (!fs.existsSync(dest) || sha(read(dest)) !== sha(data)) fs.writeFileSync(dest, data)
  }
  archive['VRCue/' + name] = [data, { level: name.endsWith('yt-dlp.exe') ? 0 : 6 }]
}
const filename = 'VRCue-' + version + '-windows-x64.zip'
const zip = zipSync(archive, { mtime: new Date(2025, 0, 1) })
const dest = path.join('out', filename)
fs.mkdirSync(path.dirname(dest), { recursive: true })
fs.writeFileSync(dest, zip)
const actual = read(dest)
const digest = sha(actual)
assert.equal(sha(zip), digest)
const verified = unzipSync(actual)
assert.deepEqual(Object.keys(verified).sort(), Object.keys(archive).sort())
for (const [name, data] of files) {
  assert.equal(sha(verified['VRCue/' + name]), sha(data))
  if (!archiveOnly) assert.equal(sha(read(path.join(target, name))), sha(data))
}
fs.writeFileSync(dest + '.sha256', digest + '  ' + filename + '\n')
const notes = read('scripts/release/notes.md')
  .toString('utf8')
  .replaceAll('{{version}}', version)
  .replaceAll('{{archive}}', filename)
  .replaceAll('{{sha256}}', digest)
const template = path.join('out', 'VRCue-' + version + '-release.template.md')
fs.writeFileSync(template, notes)
console.log(
  'Verified ' + files.size + ' files in ' + dest + ', ' + (zip.length / 1048576).toFixed(1) + ' MiB',
)
console.log('SHA256 ' + digest)
console.log('Release notes template: ' + template)
