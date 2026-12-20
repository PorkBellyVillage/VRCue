// Build-time dependency fetcher. A cached, verified setup works without network.
import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { createHash } from 'node:crypto'
import { getTool } from './download.mjs'
import { unzipSync } from 'fflate'
import assert from 'node:assert/strict'

const root = fileURLToPath(new URL('../..', import.meta.url))
const folder = path.join(root, 'target', 'portable-tools')
fs.mkdirSync(folder, { recursive: true })
const tools = JSON.parse(fs.readFileSync(new URL('tools.lock.json', import.meta.url), 'utf8'))
const sha = (bytes) => createHash('sha256').update(bytes).digest('hex')
const verified = (file, hash) => fs.existsSync(file) && sha(fs.readFileSync(file)) === hash

for (const tool of tools) {
  const output = getTool(folder, tool)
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
