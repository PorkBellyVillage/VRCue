// Assertions on a real WebView2 window. Inspect the browser's animation
// timelines directly to avoid mistaking a before/after screenshot for motion.
import assert from 'node:assert/strict'
import { setTimeout as delay } from 'node:timers/promises'

export async function assertTrack(page, selector, index, duration) {
  const track = page.locator(selector).first()
  const transition = await track.evaluate(async (node, index) => {
    const indicator = () => new DOMMatrix(getComputedStyle(node, '::before').transform).m41
    const buttons = node.querySelectorAll('button')
    const from = indicator()
    buttons[index].click()
    await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)))
    const timeline = node
      .getAnimations({ subtree: true })
      .find((a) => a.transitionProperty === 'transform' && a.effect.pseudoElement === '::before')
    const frames = timeline?.effect.getKeyframes().map((f) => f.transform)
    return {
      from,
      frames,
      duration: timeline?.effect.getTiming().duration,
      expected: buttons[index].offsetLeft,
    }
  }, index)
  assert.equal(transition.duration, duration, selector + ' ' + JSON.stringify(transition))
  assert.notEqual(transition.frames[0], transition.frames.at(-1))
  await delay(duration + 65)
  const offset = await track.evaluate(
    (node) => new DOMMatrix(getComputedStyle(node, '::before').transform).m41,
  )
  assert(Math.abs(offset - transition.expected) < 1, selector + ' failed to align')
}

export async function checkMotion({ page, shot, nav, byName }) {
  const plot = page.locator('.plot')
  const probe = plot.locator('.probe')
  const box = await plot.boundingBox()
  await plot.hover({ position: { x: 5, y: 32 } })
  await delay(250)
  assert.equal(await probe.evaluate((n) => getComputedStyle(n).opacity), '1')
  const tip = probe.locator('.tip')
  assert((await tip.boundingBox()).x >= box.x - 1)
  await plot.hover({ position: { x: Math.floor(box.width) - 4, y: 32 } })
  await delay(220)
  const right = await tip.boundingBox()
  assert(Math.abs(right.x + right.width - box.x - box.width) < 1)
  await page.mouse.move(8, 8)
  await delay(210)
  assert.equal(await probe.evaluate((n) => getComputedStyle(n).opacity), '0')
  await assertTrack(page, '.segment.range', 1, 380)
  assert.deepEqual(await page.locator('.xticks span').allTextContents(), [
    '−5 分',
    '−4 分',
    '−3 分',
    '−2 分',
    '−1 分',
    '现在',
  ])
  await shot('five-minutes')
  for (const [label, unit] of [
    ['1 小时', '分'],
    ['60 秒', '秒'],
  ]) {
    await byName(label)
    const ticks = await page.locator('.xticks span').allTextContents()
    assert.deepEqual(ticks, [60, 50, 40, 30, 20, 10].map((n) => '−' + n + ' ' + unit).concat('现在'))
  }
  await byName('添加缓存')
  await page.locator('dialog[open]').waitFor()
  await delay(310)
  const close = await page.evaluate(async () => {
    const node = document.querySelector('dialog')
    node.querySelector('.icon').click()
    await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))
    const animations = node.getAnimations().map((a) => a.effect.getKeyframes().map((f) => f.opacity))
    return { open: node.open, animations }
  })
  assert(
    close.open && close.animations.some((f) => f.length > 1 && Number(f.at(-1)) === 0),
    'No visible outro ' + JSON.stringify(close),
  )
  await page.locator('dialog').waitFor({ state: 'detached' })
  assert(
    await page.locator('.tasks button.primary').evaluate((el) => document.activeElement === el),
    'Restore dialog focus',
  )
  await byName('添加缓存')
  await page.keyboard.press('Escape')
  await page.locator('dialog').waitFor({ state: 'detached' })
  await assertTrack(page, 'nav', 2, 380)
  const check = page.locator('.domain input').first()
  await check.waitFor()
  const motion = await check.evaluate(async (el) => {
    el.click()
    await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))
    return {
      checked: el.checked,
      animations: el
        .getAnimations({ subtree: true })
        .map((a) => [a.transitionProperty, a.effect.pseudoElement]),
    }
  })
  assert(
    motion.checked && motion.animations.some(([p, target]) => target === '::after' && p === 'transform'),
    JSON.stringify(motion),
  )
  assert(await page.locator('.selection input').evaluate((n) => n.indeterminate))
  await check.click()
  await nav(6)
  await assertTrack(page, '.settings .grid > div:nth-child(2) .segment', 0, 340)
  await assertTrack(page, '.settings .grid > div:nth-child(2) .segment', 2, 340)
  await byName('检查代理')
  await page.getByText('YouTube 下载线路 · 直连', { exact: true }).waitFor()
  const info = await page
    .getByRole('button', { name: '增加同时下载数', exact: true })
    .evaluate((button) => {
      button.click()
      return [
        button.querySelector('svg').getAnimations().length,
        button.parentElement.querySelector('input').getAnimations().length,
      ]
    })
  assert(
    info.every((n) => n > 0),
    'Missing stepper feedback ' + info,
  )
  await byName('减少同时下载数')
  await page.locator('button[aria-label="减少动态效果"]').click()
  const reduced = await page.evaluate(async () => {
    const track = document.querySelector('.settings .segment')
    track.querySelectorAll('button')[1].click()
    await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))
    return track.getAnimations({ subtree: true }).map((a) => a.transitionProperty)
  })
  assert(!reduced.includes('transform'))
  await byName('撤销修改')
  const positions = await page.evaluate(async () => {
    const scroll = document.querySelector('main')
    const bounds = () => [
      document.querySelector('header').getBoundingClientRect().top,
      document.querySelector('footer').getBoundingClientRect().bottom,
    ]
    const before = bounds()
    scroll.scrollTop = scroll.scrollHeight
    await new Promise(requestAnimationFrame)
    return { before, after: bounds(), scroll: scroll.scrollTop, body: scrollY, height: innerHeight }
  })
  assert.deepEqual(positions.before, positions.after)
  assert(
    positions.scroll > 0 && positions.body === 0 && Math.abs(positions.after[1] - positions.height) < 1,
    JSON.stringify(positions),
  )
  await shot('fixed-bars')
  await nav(1)
  assert.equal(await page.locator('main').evaluate((el) => el.scrollTop), 0)
  console.log(
    'PASS animated indicators, ticks, checkbox, stepper, dialog dismissal, reduced motion and pinned bars',
  )
}

async function changeLanguage(page, name) {
  await page.locator('.language .trigger').click()
  await page.getByRole('option', { name, exact: true }).click()
}
async function checkNativeError(page, message) {
  const result = await page.evaluate(() =>
    window.__TAURI_INTERNALS__.invoke('item', { id: 'missing-test-item' }).catch(String),
  )
  assert.equal(result, message)
}

export async function prepareLocale({ page, nav, byName }) {
  const initial = await page.evaluate(() => window.__TAURI_INTERNALS__.invoke('snapshot'))
  assert.equal(initial.prefs.language, 'auto')
  assert.equal(initial.prefs.watch, false)
  assert.equal(initial.prefs.proxy, 'direct')
  const actual = await page.locator('html').getAttribute('lang')
  assert.equal(actual, initial.systemLanguage)
  console.log('Auto language', actual)
  if (actual !== 'zh-CN') {
    await nav(6)
    await changeLanguage(page, '简体中文')
    await byName('保存设置')
    await page.locator('button[aria-label="切换明暗"]:enabled').waitFor()
    await nav(1)
  }
  await checkNativeError(page, '没有找到该缓存')
}

export async function checkEnglish({ page, byName, nav, shot, measureIcons, dir }) {
  await nav(6)
  await changeLanguage(page, 'English')
  await byName('Revert changes')
  await page.getByRole('heading', { name: '设置', exact: true }).waitFor()
  await changeLanguage(page, 'English')
  await byName('Save settings')
  await page.locator('button[aria-label="Switch light and dark modes"]:enabled').waitFor()
  assert(measureIcons().english, 'Window title did not update')
  await page.reload()
  await page.locator('.summary').waitFor()
  assert.equal(await page.locator('html').getAttribute('lang'), 'en')
  assert.equal(
    (await page.evaluate(() => window.__TAURI_INTERNALS__.invoke('snapshot'))).prefs.language,
    'en',
  )
  await checkNativeError(page, 'Cached video not found')
  await byName('5 min')
  assert.deepEqual(await page.locator('.xticks span').allTextContents(), [
    '−5 min',
    '−4 min',
    '−3 min',
    '−2 min',
    '−1 min',
    'Now',
  ])
  await byName('Add video')
  await page.getByRole('heading', { name: 'Add video' }).waitFor()
  await page.keyboard.press('Escape')
  await page.locator('dialog').waitFor({ state: 'detached' })
  for (const [index, name] of [
    'home',
    'cache',
    'sources',
    'logs',
    'diagnostics',
    'settings',
  ].entries()) {
    await nav(index + 1)
    if (index === 3) await page.locator('.lineup.entry').first().waitFor()
    await shot('en-' + name)
    const raw = await page.evaluate(() =>
      [
        document.body.innerText,
        ...[...document.querySelectorAll('main [aria-label],main [title],main [placeholder]')].flatMap(
          (n) => ['aria-label', 'placeholder', 'title'].map((attr) => n.getAttribute(attr)),
        ),
      ].join('\n'),
    )
    assert(
      !/\p{Script=Han}/u.test(raw.replaceAll(dir, '')),
      'Untranslated text in ' +
        name +
        ' ' +
        raw
          .split('\n')
          .filter((line) => /\p{Script=Han}/u.test(line))
          .join(' '),
    )
  }
  await byName('View playback logs')
  await page
    .getByRole('button', { name: 'Log module', exact: true })
    .filter({ hasText: 'Playback' })
    .waitFor()
  await page.getByRole('button', { name: 'Reset filters', exact: true }).click()
  const search = page.getByRole('searchbox', { name: 'Search logs' })
  await search.fill('Portable mode')
  await page.getByText('Portable mode', { exact: false }).first().waitFor()
  await delay(450)
  assert.equal(await page.locator('.lineup.entry').count(), 1)
  await byName('Export logs')
  await page.locator('.notice').filter({ hasText: 'Exported 1 entry' }).waitFor()
  await nav(6)
  await changeLanguage(page, '简体中文')
  await byName('缓存概览')
  await byName('放弃并离开')
  await page.locator('dialog').waitFor({ state: 'detached' })
  await page.getByRole('heading', { name: 'Cache tasks' }).waitFor()
  console.log(
    'PASS language preview, save, reload, all pages, native title, log search/export and discard',
  )
}
