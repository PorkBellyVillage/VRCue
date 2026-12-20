import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { unzipSync } from 'fflate'
import { getTool } from './download.mjs'
import { writeTemplate } from './notes.mjs'

process.chdir(fileURLToPath(new URL('../..', import.meta.url)))
assert.equal(process.platform, 'win32', 'Build the installer on Windows')
const { version } = JSON.parse(fs.readFileSync('apps/desktop/src-tauri/tauri.conf.json'))
assert.match(version, /^\d+\.\d+\.\d+$/)
const base = 'VRCue-' + version + '-windows-x64'
const archive = base + '.zip'
const setup = base + '-setup.exe'
const out = path.resolve('out')
const tools = path.resolve('target/installer-tools')
const sha = (bytes) => createHash('sha256').update(bytes).digest('hex')
const run = (file, args) => execFileSync(file, args, { windowsHide: true, stdio: 'inherit' })

// Only stage the verified portable files, never an installation or a working profile.
const zip = fs.readFileSync(path.join(out, archive))
const digest = sha(zip)
assert.equal(
  fs.readFileSync(path.join(out, archive + '.sha256'), 'utf8').trim(),
  digest + '  ' + archive,
)
const files = unzipSync(zip)
const allowed = fs.readFileSync('scripts/release/portable-files.txt', 'utf8').trim().split(/\r?\n/)
assert.deepEqual(Object.keys(files).sort(), allowed.map((file) => 'VRCue/' + file).sort())
const checksums = Buffer.from(files['VRCue/Checksums.sha256']).toString('utf8').trim().split(/\r?\n/)
assert.deepEqual(
  checksums.sort(),
  allowed
    .filter((file) => file !== 'Checksums.sha256')
    .map((file) => sha(files['VRCue/' + file]) + '  ' + file)
    .sort(),
)

fs.mkdirSync(tools, { recursive: true })
const inno = getTool(tools, {
  name: 'innosetup-6.7.4.exe',
  url: 'https://github.com/jrsoftware/issrc/releases/download/is-6_7_4/innosetup-6.7.4.exe',
  sha256: 'a549929319f9120716677c685535ca4671e4b937b5fdc87e2585f32d8eb30e8c',
})
const chinese = getTool(tools, {
  name: 'ChineseSimplified.isl',
  url: 'https://raw.githubusercontent.com/jrsoftware/issrc/is-7_1_1/Files/Languages/ChineseSimplified.isl',
  sha256: 'e0b0b350e2245f3c5e65586dfe43d574f6e7f06f2261149aba284954b3fc9a8d',
})
const work = fs.mkdtempSync(path.join(tools, 'build-'))
try {
  const payload = path.join(work, 'payload')
  for (const file of allowed) {
    assert(!path.isAbsolute(file) && !file.split(/[\\/]/).includes('..'))
    const dest = path.join(payload, file)
    fs.mkdirSync(path.dirname(dest), { recursive: true })
    fs.writeFileSync(dest, files['VRCue/' + file], { flag: 'wx' })
  }
  // Extract a fresh compiler from the pinned download without registering it on this PC.
  const compiler = path.join(work, 'inno')
  run(inno, [
    '/PORTABLE=1',
    '/CURRENTUSER',
    '/VERYSILENT',
    '/SUPPRESSMSGBOXES',
    '/NORESTART',
    '/SP-',
    '/NOICONS',
    '/DIR=' + compiler,
  ])
  run(path.join(compiler, 'ISCC.exe'), [
    '/Q',
    '/DAppVer=' + version,
    '/DPayload=' + payload,
    '/DChinese=' + chinese,
    '/O' + work,
    '/F' + base + '-setup',
    'scripts/release/VRCue.iss',
  ])
  const exe = path.join(work, setup)
  const hash = sha(fs.readFileSync(exe))
  fs.renameSync(exe, path.join(out, setup))
  fs.writeFileSync(path.join(out, setup + '.sha256'), hash + '  ' + setup + '\n')
  writeTemplate(version, archive, digest, setup, hash)
  console.log('Built ' + setup + ' from ' + allowed.length + ' verified files\nSHA256 ' + hash)
} finally {
  if (path.dirname(work) === tools && path.basename(work).startsWith('build-')) {
    fs.rmSync(work, { recursive: true, force: true, maxRetries: 3 })
  }
}
