const zh = chrome.i18n.getUILanguage().startsWith('zh')
const t = zh
  ? {
      connect: '连接 VRCue',
      sync: '立即同步',
      disconnect: '停止自动同步',
      hint: '先在 VRCue 选择浏览器插件并启用连接，再登录当前浏览器的 YouTube 账号。',
      connected: '已连接，自动同步中',
      disconnected: '尚未连接',
      unavailable: '请打开 VRCue 并启用插件连接',
      'sign-in': '请确认 YouTube 登录状态，或等待当前播放结束后重试',
      updated: '上次同步',
    }
  : {
      connect: 'Connect VRCue',
      sync: 'Sync now',
      disconnect: 'Stop automatic sync',
      hint: 'Enable the extension connection in VRCue, then sign in to YouTube in this browser.',
      connected: 'Connected · automatic sync',
      disconnected: 'Not connected',
      unavailable: 'Open VRCue and enable the extension connection',
      'sign-in': 'Check YouTube sign-in or retry after current playback ends',
      updated: 'Last sync',
    }
for (const name of ['connect', 'sync', 'disconnect', 'hint'])
  document.getElementById(name).textContent = t[name]
async function render() {
  const state = await chrome.storage.local.get(['enabled', 'error', 'lastSync'])
  document.getElementById('status').textContent = state.error
    ? t[state.error] || t.unavailable
    : state.enabled
      ? t.connected
      : t.disconnected
  document.getElementById('time').textContent = state.lastSync
    ? t.updated + ' ' + new Date(state.lastSync).toLocaleTimeString()
    : ''
}
for (const action of ['connect', 'sync', 'disconnect'])
  document.getElementById(action).onclick = async () => {
    document.querySelectorAll('button').forEach((b) => (b.disabled = true))
    try {
      await chrome.runtime.sendMessage({ action })
      await render()
    } finally {
      document.querySelectorAll('button').forEach((b) => (b.disabled = false))
    }
  }
render()
