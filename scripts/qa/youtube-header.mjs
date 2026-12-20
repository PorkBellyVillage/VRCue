// All page content below is synthetic. Abort every resource request.
import { chromium } from 'playwright-core'
import { readFileSync } from 'node:fs'
import assert from 'node:assert/strict'
const check = readFileSync('apps/desktop/src-tauri/src/youtube_window/signed-in.js', 'utf8')
const browser = await chromium.launch({ channel: 'msedge', headless: true })
try {
  const context = await browser.newContext({ serviceWorkers: 'block' })
  await context.route('**/*', (route) =>
    route.request().isNavigationRequest()
      ? route.fulfill({ status: 200, contentType: 'text/html', body: '<!doctype html><body></body>' })
      : route.abort(),
  )
  const page = await context.newPage()
  const visible = async (html) => {
    await page.setContent(html)
    return page.evaluate(check)
  }
  const avatar = '<button id="avatar-btn"><img width="28" height="28"></button>'
  const header = (markup) => '<ytd-masthead>' + markup + '</ytd-masthead>'
  await page.goto('https://www.youtube.com/')
  assert.equal(await visible(header(avatar)), true)
  assert.equal(await visible(header('<a href="/signin">sign in</a>' + avatar)), false)
  assert.equal(await visible(header('<div hidden>' + avatar + '</div>')), false)
  assert.equal(await visible(header('loading')), false)
  assert.equal(await visible('<video></video>' + avatar), false)
  await page.goto('https://accounts.google.com/')
  assert.equal(await visible(header(avatar)), false)
  console.log('PASS synthetic signed-in, signed-out, loading, wrong frame and identity provider states')
} finally {
  await browser.close()
}
