import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { chromium, webkit } from 'playwright-core'
import { episode, fixture, show, silence } from './fixtures.mjs'

const engine = process.env.BROWSER === 'webkit' ? webkit : chromium
const browser = await engine.launch()
const { url, api, close } = await fixture()
const page = await browser.newPage({
  viewport: { width: 390, height: 844 },
  isMobile: true,
  hasTouch: true,
  reducedMotion: 'reduce',
})
const errors = []
page.on('pageerror', (err) => errors.push(err.message))
page.setDefaultTimeout(8000)
const button = (name) => page.getByRole('button', { name, exact: true })
const click = (name) => button(name).click()
const audio = page.locator('audio')
const remote = (action, seekTime) =>
  page.evaluate(([action, seekTime]) => window.handlers[action]({ action, seekTime }), [action, seekTime])
const position = () => audio.evaluate((a) => a.currentTime)
const advancing = (from) =>
  page.waitForFunction((t) => {
    const a = document.querySelector('audio')
    return !a.paused && a.currentTime > t + 0.1
  }, from)
const events = () => page.evaluate(() => JSON.parse(sessionStorage.getItem('soundkeep-playback')))
const retries = async () => (await events()).filter((e) => e.kind === 'resume-retry')
const setSession = (state) =>
  page.evaluate((state) => {
    navigator.audioSession.state = state
    navigator.audioSession.dispatchEvent(new Event('statechange'))
  }, state)

async function seed() {
  const bytes = silence()
  const hash = createHash('sha256').update(bytes).digest('hex')
  const params = new URLSearchParams({ path: 'Radio.wav', hash, total: bytes.length, offset: 0 })
  const res = await fetch(url + '/api/v1/uploads?' + params, {
    method: 'PUT',
    headers: { 'X-Soundkeep': '1' },
    body: bytes,
  })
  assert(res.ok, await res.text())
  const value = { ...episode, audio_url: url + '/api/v1/audio/' + hash }
  const key = JSON.stringify([episode.feed_url, episode.guid])
  const changes = [
    { key: 'episode:' + key, value },
    { key: 'star:' + key, value: { feed_url: episode.feed_url, guid: episode.guid } },
    ...Array.from({ length: 20 }, (_, i) => {
      const feed_url = show.feed_url + '?' + i
      return { key: 'fav:' + feed_url, value: { ...show, title: 'City radio ' + i, feed_url, episodes: [] } }
    }),
  ]
  assert((await api('sync', { since: 0, batch: 'player', changes })).ok)
}

async function checkBars() {
  const box = await page.evaluate(() => {
    const rect = (selector) => document.querySelector(selector).getBoundingClientRect()
    const list = document.querySelector('main')
    list.scrollTop = list.scrollHeight
    const last = list.querySelector('.row:last-child').getBoundingClientRect()
    const play = rect('.mini .play')
    return {
      top: rect('header').top,
      bottom: rect('footer').bottom,
      height: visualViewport.height,
      inset: rect('footer').bottom - rect('nav').bottom,
      scroll: list.scrollTop,
      documentScroll: window.scrollY,
      reachable: last.bottom <= rect('.mini').top && last.top >= rect('header').bottom,
      hit: !!document.elementFromPoint(play.x + play.width / 2, play.y + play.height / 2)?.closest('.play'),
    }
  })
  assert.equal(box.top, 0)
  assert.equal(box.documentScroll, 0)
  assert(Math.abs(box.bottom - box.height) <= 1)
  assert.equal(box.inset, 24)
  assert(box.scroll > 0 && box.reachable && box.hit, JSON.stringify(box))
}

try {
  await seed()
  // Exercise the registered callbacks against a real streaming audio element.
  // Desktop WebKit does not expose iPhone system controls.
  await page.addInitScript(() => {
    window.handlers = {}
    const media = navigator.mediaSession || {}
    const register = media.setActionHandler?.bind(media)
    media.setActionHandler = (name, handler) => {
      window.handlers[name] = handler
      register?.(name, handler)
    }
    if (!navigator.mediaSession) Object.defineProperty(navigator, 'mediaSession', { value: media })
    const session = Object.assign(new EventTarget(), { type: 'auto', state: 'active' })
    Object.defineProperty(navigator, 'audioSession', { value: session })
  })
  await page.goto(url)
  const { version } = await (await api('health')).json()
  await button('v' + version).waitFor()
  await click('Settings')
  await page.getByText('Soundkeep ' + version, { exact: true }).first().waitFor()
  await click('Saved')
  await click('Episodes')
  await page.locator('main .rowbody').filter({ hasText: episode.title }).click()
  await advancing(0)
  await remote('seekto', 5)
  await advancing(5)
  await remote('pause')
  await button('Play').waitFor()
  const paused = await position()
  await page.evaluate(() => window.dispatchEvent(new Event('pageshow')))
  assert(await audio.evaluate((a) => a.paused))
  await remote('play')
  await remote('play')
  await advancing(paused)
  assert.equal((await retries()).length, 0)

  // A stale "playing" state must not swallow Play. Hold the element clock
  // still until recovery seeks to the paused position.
  const stalled = await audio.evaluate((a) => {
    const time = a.currentTime
    Object.defineProperty(a, 'currentTime', {
      configurable: true,
      get: () => time,
      set: (t) => {
        delete a.currentTime
        a.currentTime = t
      },
    })
    return time
  })
  await remote('play')
  await advancing(stalled)
  assert.equal((await retries()).length, 1)
  assert((await position()) < stalled + 1)

  // A clock can move even though the previously active audio session is silent.
  await remote('pause')
  await button('Play').waitFor()
  await setSession('inactive')
  const silent = await position()
  await remote('play')
  await page.waitForFunction(() =>
    JSON.parse(sessionStorage.getItem('soundkeep-playback')).filter((e) => e.kind === 'resume-retry').length === 2,
  )
  await setSession('active')
  await advancing(silent)
  assert((await position()) < silent + 1)
  await remote('pause')
  await button('Play').waitFor()

  // Keep the output inactive to check that a recovery cannot loop, drift
  // past the unheard words, or supersede a later command.
  await setSession('inactive')
  const before = await position()
  const lastRetry = (await retries()).at(-1).t
  await remote('play')
  await button('Resume').waitFor()
  assert.equal((await retries()).filter((e) => e.t > lastRetry).length, 1)
  assert(Math.abs((await position()) - before) < 0.1)
  const last = (await retries()).at(-1).t
  await remote('play')
  await remote('seekto', 12)
  await advancing(12)
  await page.waitForTimeout(1700)
  assert((await position()) > 13)
  await remote('pause')
  await remote('play')
  await remote('pause')
  await page.waitForTimeout(1700)
  assert(await audio.evaluate((a) => a.paused))
  assert(!(await retries()).some((e) => e.t > last))
  await setSession('active')

  await click('Shows')
  await page.evaluate(() => {
    document.documentElement.style.setProperty('--top', '30px')
    document.documentElement.style.setProperty('--bottom', '24px')
  })
  const search = page.getByPlaceholder('Search saved items')
  await search.fill('City')
  await page.setViewportSize({ width: 390, height: 492 })
  await search.blur()
  for (const [width, height] of [[390, 844], [844, 390], [320, 568], [390, 844]]) {
    await page.setViewportSize({ width, height })
    await checkBars()
  }
  await click('Open now playing')
  await click('Minimize player')
  await checkBars()
  await button('Show options').last().click()
  await click('Close')
  await checkBars()
  const list = page.locator('main')
  const bottom = await list.evaluate((el) => el.scrollTop)
  const row = page.locator('[data-hold]').last()
  await row.dispatchEvent('pointerdown', { button: 0, pointerId: 1, clientX: 70, clientY: 600 })
  await page.locator('body.dragging').waitFor()
  await row.dispatchEvent('pointermove', { pointerId: 1, clientX: 70, clientY: 110 })
  await row.dispatchEvent('pointercancel', { pointerId: 1 })
  assert((await list.evaluate((el) => el.scrollTop)) < bottom)
  await click('Saved')
  assert.equal(await list.evaluate((el) => el.scrollTop), 0)
  assert.deepEqual(errors, [])
  console.log('Passed remote playback, stalled resume and bottom bar checks in ' + engine.name())
} catch (err) {
  console.error({ errors, events: await events().catch(() => []) })
  throw err
} finally {
  await browser.close()
  await close()
}
