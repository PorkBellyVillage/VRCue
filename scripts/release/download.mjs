import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import fs from 'node:fs'
import path from 'node:path'

export function getTool(folder, { name, url, sha256 }) {
  const output = path.join(folder, name)
  const verified = (file) => createHash('sha256').update(fs.readFileSync(file)).digest('hex') === sha256
  if (fs.existsSync(output) && verified(output)) return output
  assert(!process.argv.includes('--offline'), 'Missing or invalid ' + name + ' in offline mode')
  const partial = output + '.partial'
  execFileSync(
    process.platform === 'win32' ? 'curl.exe' : 'curl',
    [
      '--proto',
      '=https',
      '--proto-redir',
      '=https',
      '--fail',
      '--silent',
      '--show-error',
      '--location',
      '--retry',
      '2',
      '--max-time',
      '200',
      '--output',
      partial,
      url,
    ],
    { windowsHide: true, stdio: 'inherit' },
  )
  assert(verified(partial), 'SHA-256 mismatch for ' + name)
  fs.renameSync(partial, output)
  return output
}
