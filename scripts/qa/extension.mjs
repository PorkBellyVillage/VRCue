import vm from 'node:vm'
import fs from 'node:fs'
import assert from 'node:assert/strict'
const state = {},
  sent = []
const handlers = {}
const chrome = {
  i18n: { getUILanguage: () => 'en' },
  storage: {
    local: { get: async () => ({ ...state }), set: async (values) => Object.assign(state, values) },
  },
  cookies: {
    getAll: async () => [
      {
        domain: '.youtube.com',
        path: '/',
        name: 'SID',
        value: 'fixture',
        httpOnly: true,
        secure: true,
        hostOnly: false,
        session: true,
      },
      { domain: '.google.com', path: '/', name: 'SID', value: 'excluded', session: true },
      { domain: 'localhost.youtube.com', path: '/', name: 'SID', value: 'excluded', session: true },
    ],
    onChanged: { addListener: (fn) => (handlers.change = fn) },
  },
  runtime: {
    id: 'fixture',
    onMessage: { addListener: (fn) => (handlers.message = fn) },
    onStartup: { addListener: (fn) => (handlers.start = fn) },
    sendNativeMessage: async (host, payload) => {
      sent.push({ host, payload })
      return { ok: true, connection: 'fixture-id' }
    },
  },
  alarms: { create: () => {}, onAlarm: { addListener: (fn) => (handlers.alarm = fn) } },
}
const context = vm.createContext({ chrome, setTimeout, clearTimeout, Date })
vm.runInContext(fs.readFileSync('extensions/youtube/background.js', 'utf8'), context)
assert.equal((await vm.runInContext('synchronize()', context)).ok, false)
assert.equal(sent.length, 0)
assert.equal((await vm.runInContext('synchronize(true)', context)).ok, true)
assert(sent[0].payload.cookies.includes('#HttpOnly_.youtube.com'))
assert(!sent[0].payload.cookies.includes('excluded'))
assert.equal(state.connection, 'fixture-id')
await vm.runInContext('synchronize()', context)
assert.equal(sent[1].payload.connection, 'fixture-id')
assert.equal(
  Object.values(state).some((v) => typeof v === 'string' && v.includes('fixture\t')),
  false,
)
const manifest = JSON.parse(fs.readFileSync('extensions/youtube/manifest.json'))
assert.deepEqual(manifest.host_permissions, ['https://www.youtube.com/*', 'https://youtube.com/*'])
assert(!manifest.content_scripts && !manifest.externally_connectable)
console.log(
  'PASS extension consent, restricted cookie scope, HttpOnly, native transport and connection binding',
)
