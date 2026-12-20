// Locale registration, keys and interpolation fields are a build contract.
import assert from 'node:assert/strict'
import fs from 'node:fs'
import { fileURLToPath } from 'node:url'

process.chdir(fileURLToPath(new URL('..', import.meta.url)))
const read = (path) => JSON.parse(fs.readFileSync(path, 'utf8'))
const { languages, fallback } = read('locales/registry.json')
const registered = Object.keys(languages)
assert(registered.includes(fallback))
assert.equal(fallback, 'en')
const folders = fs
  .readdirSync('locales', { withFileTypes: true })
  .filter((entry) => entry.isDirectory())
  .map((entry) => entry.name)
assert.deepEqual(folders.sort(), [...registered].sort(), 'Locale directories and registry differ')
const matches = new Set()
const fields = (line) => Array.from(new Set([...line.matchAll(/\{(\w+)\}/g)].map((m) => m[1]))).sort()
const nativeArgs = read('locales/native-args.json')
const base = Object.fromEntries(
  ['ui', 'native'].map((group) => [group, read('locales/' + fallback + '/' + group + '.json')]),
)
for (const key of Object.keys(nativeArgs))
  assert(Object.hasOwn(base.native, key), 'Unknown native key in argument list: ' + key)
const forms = (item) => (typeof item === 'string' ? [item] : Object.values(item))
for (const tag of registered) {
  const info = languages[tag]
  assert.equal(Intl.getCanonicalLocales(tag)[0], tag)
  assert(info.name.trim())
  for (const key of info.match) {
    assert(/^[a-z]{2,8}$/.test(key), 'Expected a lowercase base language alias: ' + key)
    assert(!matches.has(key), 'Duplicate language alias ' + key)
    matches.add(key)
  }
  for (const [name, reference] of Object.entries(base)) {
    const lines = read('locales/' + tag + '/' + name + '.json')
    assert.deepEqual(
      Object.keys(lines).sort(),
      Object.keys(reference).sort(),
      tag + '/' + name + ' keys differ',
    )
    for (const [key, value] of Object.entries(lines)) {
      const at = tag + '/' + name + ' · ' + key
      if (typeof value !== 'string') {
        assert.equal(name, 'ui', at)
        assert(typeof value.other === 'string', at + ' requires “other”')
        const categories = new Intl.PluralRules(tag).resolvedOptions().pluralCategories
        for (const form of Object.keys(value))
          assert(categories.includes(form), at + ' unknown plural form ' + form)
      }
      const expected = fields(reference[key].other ?? reference[key])
      if (name === 'native')
        assert.deepEqual([...(nativeArgs[key] ?? [])].sort(), expected, at + ' signature differs')
      for (const line of forms(value)) {
        assert.equal(typeof line, 'string', at)
        assert(line.trim(), at + ' is empty')
        assert.deepEqual(fields(line), expected, at + ' variables differ')
        assert(!/[{}]/.test(line.replace(/\{\w+\}/g, '')), at + ' malformed placeholder')
        if (tag === 'en') assert(!/\p{Script=Han}/u.test(line), at + ' contains untranslated Chinese')
      }
    }
  }
}

const src = 'apps/desktop/src/'
for (const name of fs.readdirSync(src, { recursive: true })) {
  if (!/\.(svelte|ts)$/.test(name)) continue
  const lines = fs.readFileSync(src + name, 'utf8').split('\n')
  for (const [i, line] of lines.entries()) {
    if (/^\s*(\/\/|\/\*|\*|<!--)/.test(line)) continue
    assert(!/\p{Script=Han}/u.test(line), name + ':' + (i + 1) + ' · move UI text into locales')
  }
}
console.log(
  'Verified ' +
    registered.join(', ') +
    ' · ' +
    Object.keys(base.ui).length +
    ' UI keys, ' +
    Object.keys(base.native).length +
    ' native keys',
)
