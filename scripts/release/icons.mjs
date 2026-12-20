// Compile the desktop artwork directly to each display size. Windows can
// choose a PNG frame without enlarging a caption icon or reducing a large one.
import assert from 'node:assert/strict'
import fs from 'node:fs'
import { fileURLToPath } from 'node:url'
import { Resvg } from '@resvg/resvg-js'

process.chdir(fileURLToPath(new URL('../..', import.meta.url)))
const folder = 'apps/desktop/src-tauri/icons/'
const master = fs.readFileSync(folder + 'app.svg', 'utf8')
const small = fs.readFileSync(folder + 'app-small.svg', 'utf8')
// The small tile occupies [3,97] on both axes. Fit that box to whole device
// pixels so the straight edges don't sit between two partially covered rows.
const tile = small.replace('viewBox="0 0 100 100"', 'viewBox="3 3 94 94"')
assert.notEqual(small, tile, 'Check the viewBox of app-small.svg')

const sizes = new Set([80, 128, 256])
for (let percent = 100; percent <= 400; percent += 25) {
  sizes.add((16 * percent) / 100)
  sizes.add((24 * percent) / 100)
}
const pixels = Array.from(sizes).sort((a, b) => a - b)
const directory = Buffer.alloc(6 + 16 * pixels.length)
directory.writeUInt16LE(1, 2) // ICONDIR, type ICO
directory.writeUInt16LE(pixels.length, 4)
let offset = directory.length
const frames = pixels.map((size, index) => {
  const picture = new Resvg(size <= 48 ? tile : master, {
    font: { loadSystemFonts: false },
    fitTo: { mode: 'width', value: size },
  }).render()
  assert.equal(picture.width, size)
  assert.equal(picture.height, size)
  const data = picture.asPng()
  const at = 6 + 16 * index
  directory[at] = directory[at + 1] = size === 256 ? 0 : size
  directory.writeUInt16LE(1, at + 4)
  directory.writeUInt16LE(32, at + 6)
  directory.writeUInt32LE(data.length, at + 8)
  directory.writeUInt32LE(offset, at + 12)
  offset += data.length
  return data
})
const ico = Buffer.concat([directory, ...frames])
const output = folder + 'icon.ico'
if (!fs.existsSync(output) || !fs.readFileSync(output).equals(ico)) {
  assert(!process.argv.includes('--check'), 'Run npm run icons to update the desktop icon')
  fs.writeFileSync(output, ico)
}
console.log('Verified ' + frames.length + ' icon sizes · ' + pixels.join(', '))
