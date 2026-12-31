// Build the resolver before the desktop so the desktop can authenticate its
// own bundled upgrade without relying on a mutable checksum file.
import { execFileSync } from 'node:child_process'
import { readFileSync } from 'node:fs'
import { createHash } from 'node:crypto'
import { fileURLToPath } from 'node:url'

process.chdir(fileURLToPath(new URL('../..', import.meta.url)))
// Keep absolute paths from generated Rust sources out of the portable binaries.
const flags = process.env.CARGO_ENCODED_RUSTFLAGS
  ? process.env.CARGO_ENCODED_RUSTFLAGS.split('\x1f')
  : (process.env.RUSTFLAGS || '').split(' ').filter(Boolean)
flags.push('--remap-path-prefix=' + process.cwd() + '=.')
process.env.CARGO_ENCODED_RUSTFLAGS = flags.join('\x1f')
const args = ['build', '--release', '--locked', '--bins']
if (process.argv.includes('--offline')) args.push('--offline')
const build = (packages, env = process.env) =>
  execFileSync('cargo', [...args, ...packages.flatMap((name) => ['-p', name])], {
    stdio: 'inherit',
    env,
  })
build(['vrcue-bridge', 'vrcue-runtime'])
const pin = (name) =>
  createHash('sha256')
    .update(readFileSync('target/release/' + name))
    .digest('hex')
build(['vrcue-desktop'], {
  ...process.env,
  VRCUE_BRIDGE_PIN: pin('VRCueBridge.exe'),
  VRCUE_HOST_PIN: pin('VRCueHost.exe'),
})
