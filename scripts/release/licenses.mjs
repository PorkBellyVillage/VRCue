import fs from 'node:fs'
import path from 'node:path'
import { execFileSync } from 'node:child_process'

// Include the build-time dependencies as well as shipped components. Never write
// the local cargo cache path or workspace location into distribution notices.
export function notices() {
  const cargo = JSON.parse(
    execFileSync(
      'cargo',
      [
        'metadata',
        '--locked',
        '--offline',
        '--format-version',
        '1',
        '--filter-platform',
        'x86_64-pc-windows-msvc',
      ],
      { encoding: 'utf8', windowsHide: true, maxBuffer: 32 * 1024 * 1024 },
    ),
  )
  const packages = cargo.packages
    .filter((p) => p.source)
    .map((p) => ({
      label: p.name + ' ' + p.version,
      license: p.license || 'see upstream license',
      directory: path.dirname(p.manifest_path),
      link: 'https://crates.io/crates/' + p.name + '/' + p.version,
    }))
  for (const name of [
    'svelte',
    '@tauri-apps/api',
    '@lucide/svelte',
    '@resvg/resvg-js',
    'shaka-player',
  ]) {
    const directory = path.resolve('node_modules', name)
    const p = JSON.parse(fs.readFileSync(path.join(directory, 'package.json'), 'utf8'))
    packages.push({
      label: p.name + ' ' + p.version,
      license: p.license,
      directory,
      link: 'https://www.npmjs.com/package/' + p.name + '/v/' + p.version,
    })
  }
  const texts = new Map()
  const index = []
  for (const p of packages) {
    const keys = []
    const files = fs
      .readdirSync(p.directory, { withFileTypes: true })
      .filter(
        (file) =>
          file.isFile() &&
          /^(?:licen[cs]e|notice|copyright|copying|unlicense)(?:[.\-_ ].*)?$/i.test(file.name),
      )
      .sort((a, b) => a.name.localeCompare(b.name))
    for (const entry of files) {
      const file = path.join(p.directory, entry.name)
      const content = fs.readFileSync(file, 'utf8').trim().replace(/\r\n/g, '\n')
      if (!content || content.includes('\0')) continue
      if (!texts.has(content)) texts.set(content, texts.size + 1)
      keys.push('[' + texts.get(content) + ']')
    }
    index.push([p.label, p.license, p.link, ...keys].join('  '))
  }
  return [
    'VRCue desktop and build dependencies',
    ...index,
    '',
    ...Array.from(texts, ([text, i]) => '[' + i + ']\n' + text + '\n'),
  ].join('\n')
}
