const HOST = 'com.vrcue.youtube'
let active = Promise.resolve()
function jar(cookies) {
  const now = Date.now() / 1000
  return (
    '# Netscape HTTP Cookie File\n' +
    cookies
      .filter(
        (c) =>
          ['youtube.com', '.youtube.com', 'www.youtube.com', '.www.youtube.com'].includes(c.domain) &&
          (!c.expirationDate || c.expirationDate > now) &&
          !c.partitionKey &&
          [c.domain, c.path, c.name, c.value].every(
            (v) => typeof v === 'string' && !/[\t\r\n\0]/.test(v),
          ),
      )
      .map((c) =>
        [
          (c.httpOnly ? '#HttpOnly_' : '') + c.domain,
          c.hostOnly ? 'FALSE' : 'TRUE',
          c.path,
          c.secure ? 'TRUE' : 'FALSE',
          c.session ? '0' : String(Math.floor(c.expirationDate || 0)),
          c.name,
          c.value,
        ].join('\t'),
      )
      .sort()
      .join('\n') +
    '\n'
  )
}
async function synchronize(connect = false) {
  const state = await chrome.storage.local.get(['enabled', 'connection'])
  if (!connect && !state.enabled) return { ok: false, error: 'disconnected' }
  try {
    const cookies = jar(await chrome.cookies.getAll({ url: 'https://www.youtube.com/' }))
    const response = await chrome.runtime.sendNativeMessage(HOST, {
      cookies,
      connect,
      connection: state.connection || '',
    })
    await chrome.storage.local.set({
      connection: response.connection || state.connection || '',
      enabled: response.ok ? true : response.error === 'disconnected' ? false : !!state.enabled,
      lastSync: response.ok ? Date.now() : 0,
      error: response.ok ? '' : response.error,
    })
    return response
  } catch {
    await chrome.storage.local.set({ error: 'unavailable' })
    return { ok: false, error: 'unavailable' }
  }
}
function queue(connect = false) {
  const next = active.then(() => synchronize(connect))
  active = next.catch(() => {})
  return next
}
chrome.runtime.onMessage.addListener((message, sender, reply) => {
  if (sender.id !== chrome.runtime.id) return
  if (message.action === 'connect') {
    queue(true).then(reply)
    return true
  }
  if (message.action === 'disconnect') {
    chrome.storage.local
      .set({ enabled: false, error: 'disconnected', lastSync: 0 })
      .then(() => reply({ ok: true }))
    return true
  }
  if (message.action === 'sync') {
    queue().then(reply)
    return true
  }
})
let debounce
chrome.cookies.onChanged.addListener(({ cookie }) => {
  if (!['youtube.com', '.youtube.com', 'www.youtube.com', '.www.youtube.com'].includes(cookie.domain))
    return
  clearTimeout(debounce)
  debounce = setTimeout(() => {
    queue()
  }, 500)
})
chrome.alarms.create('sync', { periodInMinutes: 1 })
chrome.alarms.onAlarm.addListener((alarm) => {
  if (alarm.name === 'sync') queue()
})
chrome.runtime.onStartup.addListener(() => {
  queue()
})
