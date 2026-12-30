import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { chromium, webkit } from 'playwright-core'
import { episode, fixture, show, silence } from './fixtures.mjs'

const engine = process.env.BROWSER === 'webkit' ? webkit : chromium
const systemControls = process.env.VITE_TEST_NATIVE_CONTROLS === '1'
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
  page.evaluate(([action, seekTime, system]) => {
    if (system && (action === 'play' || action === 'pause')) {
      // WebKit's default action operates directly on the active element.
      const element = document.querySelector('audio')
      if (action === 'pause') element.pause()
      else void element.play()
      return
    }
    window.handlers[action]({ action, seekTime })
  }, [action, seekTime, systemControls])
const position = () => audio.evaluate((a) => a.currentTime)
const advancing = (from) =>
  page.waitForFunction((t) => {
    const a = document.querySelector('audio')
    return !a.paused && a.currentTime > t + 0.1
  }, from)
const events = () => page.evaluate(() => JSON.parse(localStorage.getItem('soundkeep-playback')))
const waitForEvent = (kind) => page.waitForFunction((kind) =>
  JSON.parse(localStorage.getItem('soundkeep-playback')).some((e) => e.kind === kind), kind)
const visibility = (hidden) =>
  page.evaluate((hidden) => {
    Object.defineProperty(document, 'hidden', { configurable: true, value: hidden })
    Object.defineProperty(document, 'visibilityState', { configurable: true, value: hidden ? 'hidden' : 'visible' })
    document.dispatchEvent(new Event('visibilitychange'))
  }, hidden)
const retries = async () => (await events()).filter((e) => e.kind === 'resume-retry')
const keepAliveRunning = () => audio.evaluate((a) => a.keepAlive?.state === 'running')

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

async function checkWaiting() {
  // Wait for the initial seek and playing event, not just the media clock.
  await button('Pause').waitFor()
  await remote('pause')
  await button('Play').waitFor()
  const before = await audio.evaluate((a) => {
    const time = a.currentTime
    Object.defineProperty(a, 'readyState', { configurable: true, value: a.HAVE_CURRENT_DATA })
    Object.defineProperty(a, 'currentTime', {
      configurable: true,
      get: () => time,
      set: (t) => {
        delete a.currentTime
        delete a.readyState
        a.currentTime = t
      },
    })
    return time
  })
  await remote('play')
  await audio.evaluate((a) => a.dispatchEvent(new Event('waiting')))
  // Waiting without new data must not disable the recovery timer permanently.
  await page.waitForFunction(
    () => JSON.parse(localStorage.getItem('soundkeep-playback'))
      .some((e) => e.kind === 'resume-retry' && e.detail.includes('waiting')),
    undefined,
    { timeout: 15000 },
  )
  await advancing(before)
  assert((await position()) < before + 1.5)
}

async function checkKeepAlive() {
  if (systemControls) {
    assert(!(await keepAliveRunning()))
    return
  }
  // This desktop WebKit build has no AudioContext, so the quiet signal cannot start.
  if (!(await page.evaluate(() => typeof AudioContext === 'function' || typeof webkitAudioContext === 'function')))
    return
  await button('Pause').waitFor()
  assert.equal(await page.locator('audio').count(), 1)
  assert(await keepAliveRunning(), 'The quiet signal should run during playback')
  assert.equal(
    await audio.evaluate((a) => !a.keepAlive || a.keepAlive.state !== 'running'),
    false,
  )

  await visibility(true)
  await remote('pause')
  await button('Play').waitFor()
  assert(await keepAliveRunning(), 'A hidden pause should keep the quiet signal')
  await waitForEvent('keepalive-start')
  assert((await events()).some((e) => e.detail.includes('running')), 'Events should record the keep-alive state')

  await audio.evaluate((a) => a.keepAlive.suspend())
  await waitForEvent('keepalive-lost')
  await page.waitForTimeout(200)
  assert(!(await keepAliveRunning()), 'An outside stop must not restart the quiet signal')

  await visibility(false)
  await remote('play')
  await button('Pause').waitFor()
  await click('Pause')
  await button('Play').waitFor()
  assert(!(await keepAliveRunning()), 'An in-app pause should stop the quiet signal')
  await waitForEvent('keepalive-stop')

  await click('Play')
  await button('Pause').waitFor()
  await page.clock.install()
  await visibility(true)
  await remote('pause')
  await button('Play').waitFor()
  assert(await keepAliveRunning())
  const stops = (await events()).filter((e) => e.kind === 'keepalive-stop').length
  await page.clock.fastForward(2 * 60 * 60 * 1000)
  await page.waitForFunction(
    (n) => JSON.parse(localStorage.getItem('soundkeep-playback')).filter((e) => e.kind === 'keepalive-stop').length > n,
    stops,
  )
  assert(!(await keepAliveRunning()), 'The quiet signal should stop after two hours paused')
  await page.clock.resume()
  await visibility(false)
  await click('Play')
  await button('Pause').waitFor()
}

async function checkInterruptedSave() {
  // Model a pagehide where the IndexedDB write doesn't finish before a new
  // launch. The clock is ahead of the last timeupdate and the last DB save.
  const end = await audio.evaluate((a) => {
    const old = a.currentTime
    const put = IDBObjectStore.prototype.put
    IDBObjectStore.prototype.put = function (value, key) {
      if (this.name === 'meta' && key === 'prefs') value = { ...value, position: old }
      return put.call(this, value, key)
    }
    const end = old + 7.8
    Object.defineProperty(a, 'currentTime', { configurable: true, get: () => end })
    window.dispatchEvent(new Event('pagehide'))
    return end
  })
  await page.reload()
  await button('Play').waitFor()
  assert(await audio.evaluate((a) => a.paused))
  const launch = (await events()).findLast((e) => e.kind === 'launch')
  assert(launch.detail.includes(end.toFixed(2) + 's'), launch.detail)
  await click('Play')
  await advancing(end)
  assert((await position()) < end + 1.5)
}

async function checkEventsAndQueue() {
  const saved = await position()
  await click('Settings')
  await click('Playback events')
  const log = page.locator('.playbacklog')
  await log.getByText('resume-stalled', { exact: true }).waitFor()
  await visibility(true)
  await log.locator('li').first().getByText('hidden', { exact: true }).waitFor()
  await visibility(false)
  const last = (await events()).at(-1)
  await page.evaluate(() => {
    Object.defineProperty(navigator, 'clipboard', {
      value: { writeText: async (s) => (window.copied = s) },
    })
  })
  await click('Copy events')
  const copied = await page.evaluate(() => window.copied)
  assert(copied.includes('resume-stalled') && !copied.includes(episode.title) && !copied.includes(url))
  await page.evaluate(() => sessionStorage.clear())
  await page.reload()
  await button('Play').waitFor()
  assert(await audio.evaluate((a) => a.paused))
  const history = await events()
  assert(history.some((e) => e.kind === 'launch' && e.t >= last.t))
  assert(history.some((e) => e.t === last.t && e.kind === last.kind))
  await click('Playback events')
  await log.getByText('launch', { exact: true }).first().waitFor()
  assert(await log.evaluate((el) => el.scrollWidth <= el.clientWidth))
  await page.screenshot({ path: 'test-results/playback-events-' + engine.name() + '.png' })
  await click('Close')
  await click('Play')
  await advancing(saved)
  assert((await position()) < saved + 1.5)
  await checkWaiting()
  await page.waitForFunction(() => {
    const log = JSON.parse(localStorage.getItem('soundkeep-playback'))
    return log.findLastIndex((e) => e.kind === 'resumed') > log.findLastIndex((e) => e.kind === 'resume-retry')
  })
  await checkInterruptedSave()

  // End an episode while hidden. The next entry should use the same element
  // without clearing its source or briefly publishing a system Pause.
  await click('Saved')
  await click('Episodes')
  await click('Options for ' + episode.title)
  await click('Play next')
  await visibility(true)
  await audio.evaluate((a) => {
    window.originalAudio = a
    const observer = new MutationObserver((records) => {
      if (records.some((r) => r.oldValue === null) || !a.getAttribute('src')) window.detached = true
    })
    observer.observe(a, { attributes: true, attributeFilter: ['src'], attributeOldValue: true })
  })
  await remote('seekto', 44.5)
  await waitForEvent('queue-next')
  await waitForEvent('ended')
  await advancing(0)
  assert((await position()) < 4)
  assert(await audio.evaluate((a) => window.originalAudio === a && !window.detached))
  const recent = await events()
  const handoff = recent.slice(recent.findLastIndex((e) => e.kind === 'ended'))
  assert.match(handoff.find((e) => e.kind === 'queue-next').detail, /stream.*hidden/)
  assert(!handoff.some((e) => e.kind === 'pause'))
  await remote('seekto', 44.5)
  await waitForEvent('queue-end')
  await visibility(false)
  assert(await audio.evaluate((a) => a.paused))
  assert((await events()).length <= 60)
  // A checkpoint from a completed item must not rewind the next launch.
  await page.reload()
  await button('Play').waitFor()
  assert.match((await events()).findLast((e) => e.kind === 'launch').detail, / · 0\.00s · /)
  await click('Play')
  await advancing(0)
  await checkKeepAlive()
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
  await page.screenshot({ path: 'test-results/player-settings-' + engine.name() + '.png' })
  assert.equal(await page.evaluate(() => !!window.handlers.play), !systemControls)
  assert.equal(await page.evaluate(() => !!window.handlers.pause), !systemControls)
  assert.equal(await page.evaluate(() => typeof window.handlers.seekforward), 'function')
  await click('Playback events')
  await page.getByText('No playback events yet.', { exact: false }).waitFor()
  await click('Close')
  await click('Saved')
  await click('Episodes')
  await page.locator('main .rowbody').filter({ hasText: episode.title }).click()
  await advancing(0)
  await remote('seekto', 5)
  await advancing(5)
  await visibility(true)
  await remote('pause')
  await button('Play').waitFor()
  const paused = await position()
  // If iOS never delivers Play, coming back to the app must not start audio.
  await visibility(false)
  assert(await audio.evaluate((a) => a.paused))
  assert(!(await events()).some((e) => e.kind === 'remote-play'))
  await visibility(true)
  await remote('play')
  await remote('play')
  await advancing(paused)
  await waitForEvent('resumed')
  await visibility(false)
  const play = (await events()).find((e) => e.kind === 'remote-play')
  if (systemControls) assert(!play)
  else assert.match(play.detail, /hidden/)
  assert.equal((await retries()).length, 0)

  // A slow start that is still moving must not be treated as a stall.
  await remote('pause')
  await button('Play').waitFor()
  const slowFrom = await audio.evaluate((a) => {
    const time = a.currentTime
    let clock = time
    Object.defineProperty(a, 'currentTime', {
      configurable: true,
      get: () => clock,
      set: (t) => {
        clock = t
      },
    })
    window.advanceSlowly = () => {
      clock += 0.2
      a.dispatchEvent(new Event('timeupdate'))
    }
    return time
  })
  const retriesBeforeSlow = (await retries()).length
  await remote('play')
  for (let i = 0; i < 4; i++) {
    await page.evaluate(() => window.advanceSlowly())
    await page.waitForTimeout(500)
  }
  assert.equal((await retries()).length, retriesBeforeSlow, 'A moving clock must not retry')
  assert((await position()) > slowFrom)
  await audio.evaluate((a) => {
    delete a.currentTime
  })
  await remote('pause')
  await button('Play').waitFor()
  await remote('play')
  await advancing(await position())

  // Simulate one short burst of progress before the clock freezes. In the
  // normal build a stale "playing" state must still accept remote Play.
  if (systemControls) {
    await remote('pause')
    await button('Play').waitFor()
  }
  const stalled = await audio.evaluate((a) => {
    const time = a.currentTime
    let frozen = time
    Object.defineProperty(a, 'currentTime', {
      configurable: true,
      get: () => frozen,
      set: (t) => {
        delete a.currentTime
        a.currentTime = t
      },
    })
    window.freezeAfterFirstSample = () => {
      frozen += 0.15
      a.dispatchEvent(new Event('timeupdate'))
    }
    return time
  })
  await remote('play')
  await page.evaluate(() => window.freezeAfterFirstSample())
  await waitForEvent('resume-retry')
  await advancing(stalled + 0.1)
  assert.equal((await retries()).length, 1)
  assert((await position()) < stalled + 1)

  // Freeze the clock so recovery retries once and then stops at the pause point.
  await remote('pause')
  await button('Play').waitFor()
  const before = await audio.evaluate((a) => {
    const time = a.currentTime
    Object.defineProperty(a, 'currentTime', {
      configurable: true,
      get: () => time,
      set: () => {},
    })
    return time
  })
  const lastRetry = (await retries()).at(-1)?.t || 0
  await remote('play')
  await button('Resume').waitFor()
  await waitForEvent('resume-stalled')
  assert.equal((await retries()).filter((e) => e.t > lastRetry).length, 1)
  assert(Math.abs((await position()) - before) < 0.1)
  const last = (await retries()).at(-1).t
  await audio.evaluate((a) => {
    delete a.currentTime
  })
  await remote('play')
  await remote('seekto', 12)
  await advancing(12)
  await page.waitForTimeout(1700)
  assert((await position()) > 13)
  await remote('pause')
  await button('Play').waitFor()
  await remote('play')
  await remote('pause')
  await page.waitForTimeout(1700)
  assert(await audio.evaluate((a) => a.paused))
  assert(!(await retries()).some((e) => e.t > last))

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
  await checkEventsAndQueue()
  assert.deepEqual(errors, [])
  console.log('Passed ' + (systemControls ? 'system' : 'Soundkeep') + ' controls, recovery, playback events, queue and bottom bar checks in ' + engine.name())
} catch (err) {
  console.error({ errors, events: await events().catch(() => []) })
  throw err
} finally {
  await browser.close()
  await close()
}
