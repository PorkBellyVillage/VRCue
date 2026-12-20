// Build-time dependency fetcher. A cached, verified setup works without network.
import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { createHash } from 'node:crypto'
import { execFileSync } from 'node:child_process'
import { unzipSync } from 'fflate'
import assert from 'node:assert/strict'

const root = fileURLToPath(new URL('../..', import.meta.url))
const folder = path.join(root, 'target', 'portable-tools')
const offline = process.argv.includes('--offline')
fs.mkdirSync(folder, { recursive: true })
const tools = JSON.parse(fs.readFileSync(new URL('tools.lock.json', import.meta.url), 'utf8'))
const sha = (bytes) => createHash('sha256').update(bytes).digest('hex')
const verified = (file, hash) => fs.existsSync(file) && sha(fs.readFileSync(file)) === hash

for (const tool of tools) {
  const output = path.join(folder, tool.name)
  if (!verified(output, tool.sha256)) {
    assert(!offline, 'Missing or invalid ' + tool.name + ' in offline mode')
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
        tool.url,
      ],
      { windowsHide: true, stdio: 'inherit' },
    )
    assert(verified(partial, tool.sha256), 'SHA-256 mismatch for ' + tool.name)
    fs.renameSync(partial, output)
  }
  if (tool.extract) {
    const binary = path.join(folder, tool.extract)
    if (!verified(binary, tool.extractedSha256)) {
      const entries = unzipSync(fs.readFileSync(output), {
        filter: (file) => file.name === tool.extract,
      })
      assert.equal(sha(entries[tool.extract]), tool.extractedSha256, 'Invalid ' + tool.extract)
      fs.writeFileSync(binary, entries[tool.extract])
    }
  }
  console.log('Verified ' + tool.output)
}
