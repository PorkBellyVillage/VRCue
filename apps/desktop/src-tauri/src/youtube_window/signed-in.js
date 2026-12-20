// Only a yes/no answer about visible YouTube navigation controls.
// Never inspect account forms, user text, storage or network data.
(() => {
  if (!['https://www.youtube.com', 'https://youtube.com'].includes(location.origin)) return false
  const header = document.querySelector('ytd-masthead, #masthead, header')
  if (!header) return false
  const visible = node => !!node && node.getClientRects().length > 0 &&
    getComputedStyle(node).visibility === 'visible'
  const avatar = header.querySelector('#avatar-btn, button.yt-spec-avatar-shape, button#avatar-button')
  const login = header.querySelector('a[href*="accounts.google.com/ServiceLogin"], a[href^="/signin"]')
  return visible(avatar) && !!avatar.querySelector('img') && !visible(login)
})()
