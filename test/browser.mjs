import assert from 'node:assert/strict'
import { chromium, webkit } from 'playwright-core'
import { createHash, randomUUID } from 'node:crypto'
import { mkdir, readFile, writeFile, cp, rm, mkdtemp } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { fixture, silence, episode, show, feed_url } from './fixtures.mjs'
const dist = await mkdtemp(join(tmpdir(), 'soundkeep-web-'))
const meta = JSON.parse(await readFile('dist/current.json'))
await cp('dist/' + meta.id, join(dist, meta.id), { recursive: true })
await writeFile(join(dist, 'current.json'), JSON.stringify(meta))
const { url, api, close } = await fixture({ dist })
const isWebKit = process.env.BROWSER === 'webkit'
const tablet = process.argv.includes('--ipad')
const browser = await (isWebKit ? webkit : chromium).launch()
const context = await browser.newContext({
  viewport: tablet ? { width: 820, height: 1180 } : { width: 390, height: 844 },
  isMobile: true,
  hasTouch: true,
})
const page = await context.newPage()
const errors = []
const notices = []
await page.exposeFunction('reportNotice', (s) => notices.push(s))
await page.addInitScript(() => {
  let last = ''
  new MutationObserver(() => {
    const notice = document.querySelector('.toast')?.textContent
    if (notice && last !== notice) {
      last = notice
      window.reportNotice(notice)
    }
  }).observe(document, { subtree: true, childList: true, characterData: true })
})
page.setDefaultTimeout(10000)
page.on('pageerror', (err) => {
  errors.push(err.message)
  console.error(err)
})
page.on('console', (m) => {
  if (m.type() === 'error') console.error(m.text().slice(0, 240))
})
const button = (name) => page.getByRole('button', { name, exact: true }).first()
const click = async (name) => button(name).click()
const snap = (name) => page.screenshot({ animations: 'disabled', path: 'test-results/' + name + '.png' })
const wait = async (fn) => {
  for (let i = 0; i < 100; i++) {
    if (await fn()) return
    await page.waitForTimeout(100)
  }
  throw Error('Timed out waiting for ' + fn)
}
const updates = async () => (await api('sync', { changes: [], since: 0, batch: randomUUID() })).json()
const sample = silence()
let transfers = 0
await context.addInitScript(() => {
  const original = window.fetch
  window.fetch = async (url, init) => {
    if (String(url).startsWith('https://api.podcastindex.org/api/1.0/stats/current')) {
      const headers = new Headers(init.headers)
      if (!headers.get('Authorization') || !headers.get('X-Auth-Date'))
        return Response.json({}, { status: 401 })
      const key = headers.get('X-Auth-Key')
      if (key === 'malformed') return Response.json({ status: 'true' })
      if (key !== 'fixture') {
        await new Promise((resolve) => setTimeout(resolve, 600))
        return Response.json({ status: 'false' }, { status: 401 })
      }
      return Response.json({ status: 'true', stats: { feedCountTotal: 2000 } })
    }
    if (String(url).startsWith('https://itunes.apple.com/')) {
      if (init.credentials !== 'omit' || [...new Headers(init.headers).keys()].length)
        throw Error('Unexpected credentials')
      const row = String(url).includes('/search?')
        ? {
            collectionId: 4321,
            feedUrl: 'https://blocked.example/feed.xml',
            collectionName: 'Harbor Radio',
            artistName: 'Presenter',
          }
        : {
            collectionId: 4321,
            episodeUrl: 'https://blocked.example/audio.mp3',
            trackName: 'On the quay',
            trackTimeMillis: 60000,
          }
      return Response.json({ results: [row] })
    }
    if (String(url).startsWith('https://blocked.example/')) throw new TypeError('RSS unavailable')
    return original(url, init)
  }
})
const rssXML =
  '<rss><channel><title>Sounds of the City</title><author>City Radio</author><item><title>The night ferry</title><guid>ep1</guid><duration>45</duration><enclosure url="' +
  episode.audio_url +
  '"/></item></channel></rss>'
// In WebKit, requests from a service-worker-controlled page bypass Playwright
// routes. Stub only the two public hosts and the loss of the private route.
if (isWebKit) {
  await context.exposeFunction('podcastAudio', () => {
    transfers++
    return sample.toString('base64')
  })
  await context.addInitScript(
    ({ feed, rssXML }) => {
      const original = window.fetch
      window.fetch = async (url, init) => {
        if (String(url).startsWith('https://api.podcastindex.org/') && !String(url).includes('stats/current')) {
          if (String(url).includes('search/byterm')) {
            window.searchHeaders = Object.fromEntries(new Headers(init.headers))
          }
          return Response.json({ status: 'true', feeds: [feed] })
        }
        if (String(url).startsWith('https://podcast.example/')) {
          if (url.endsWith('.xml'))
            return new Response(rssXML, { headers: { 'Content-Type': 'application/xml' } })
          const bytes = Uint8Array.from(atob(await window.podcastAudio()), (c) => c.charCodeAt(0))
          return new Response(bytes, { headers: { 'Content-Type': 'audio/wav' } })
        }
        if (sessionStorage.tailnetDown && String(url).startsWith('/api/v1/'))
          throw new TypeError('Server unavailable')
        return original(url, init)
      }
    },
    { feed: { ...show, url: feed_url }, rssXML },
  )
}
await context.route('https://podcast.example/**', (route) => {
  const rss = route.request().url().endsWith('.xml')
  if (!rss) transfers++
  return route.fulfill({
    status: 200,
    contentType: rss ? 'application/xml' : 'audio/wav',
    headers: { 'Access-Control-Allow-Origin': '*' },
    body: rss ? rssXML : sample,
  })
})
async function run() {
  await mkdir('test-results', { recursive: true })
  await page.goto(url)
  await button('Server connected').waitFor()
  await page.evaluate(() => navigator.serviceWorker.ready.then(() => true))
  await page.waitForTimeout(350)
  await snap('podcasts')
  await click('Settings')
  await page.getByText(/Ready offline/).waitFor()
  await snap('settings')
  await page.getByRole('button', { name: /Theme/ }).first().click()
  assert.equal(await page.locator('.themes button').count(), 31)
  await click('Osaka Jade')
  await click('Close')
  const { code } = await (await api('pair', { apiKey: 'fixture', secret: 'fixture-secret' })).json()
  await context.route('https://api.podcastindex.org/**', (route) =>
    route.fulfill({
      json: { status: 'true', feeds: [{ ...show, url: feed_url }] },
      headers: {
        'Access-Control-Allow-Origin': '*',
        'Access-Control-Allow-Headers': 'Authorization,X-Auth-Date,X-Auth-Key',
      },
    }),
  )
  await page
    .getByRole('button', { name: /Podcast Index/ })
    .first()
    .click()
  const apiStatus = page.locator('dialog [role=status]')
  const expectStatus = (label) => apiStatus.filter({ hasText: label }).waitFor()
  await expectStatus('Not configured')
  await page.getByText('Enter credentials manually').click()
  const keyField = page.getByPlaceholder('API key')
  const secretField = page.getByPlaceholder('API secret')
  for (const field of [keyField, secretField, page.getByLabel('Pairing code')])
    assert.equal(await field.getAttribute('type'), 'password')
  await keyField.fill('malformed')
  await secretField.fill('example-secret')
  await click('Save and check')
  await expectStatus('Connection failed')
  assert.equal(await button('Forget credentials').count(), 0)
  await page.getByLabel('Pairing code').fill(code)
  await click('Pair with desktop')
  await expectStatus('Connected')
  await apiStatus.locator('svg').waitFor()
  assert.equal(await apiStatus.evaluate((e) => getComputedStyle(e).color), 'rgb(91, 225, 148)')
  assert(!(await button('Forget credentials').getAttribute('class')).includes('danger'))
  await keyField.fill('invalid')
  await secretField.fill('invalid-secret')
  await click('Save and check')
  await expectStatus('Verifying')
  await expectStatus('Connection failed')
  await page.getByText('Podcast Index rejected the key or secret.').waitFor()
  await click('Check saved credentials')
  await expectStatus('Connected')
  await snap('podcast-index' + (tablet ? '-ipad' : ''))
  page.once('dialog', (dialog) => dialog.accept())
  await click('Forget credentials')
  await expectStatus('Not configured')
  await keyField.fill('fixture')
  await secretField.fill('fixture-secret')
  await click('Save and check')
  await expectStatus('Connected')
  await click('Close')
  if (process.argv.includes('--credentials-only')) {
    await page.reload()
    await page.getByRole('button', { name: /Podcast Index/ }).getByText('Connected').waitFor()
    assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth))
    assert(!JSON.stringify(await updates()).includes('fixture-secret'))
    assert.deepEqual(errors, [])
    console.log('Passed Podcast Index setup, validation, replacement, removal and relaunch.')
    return
  }
  const first = await api('sync', {
    since: 0,
    batch: 'desktop',
    changes: [
      { key: 'fav:' + feed_url, value: show },
      { key: 'groups', value: [{ Show: feed_url }] },
    ],
  })
  assert(first.ok)
  const hash = createHash('sha256').update(sample).digest('hex')
  const params = { path: 'Harbor/Quiet.wav', hash, total: sample.length, offset: 0 }
  const upload = await fetch(url + '/api/v1/uploads?' + new URLSearchParams(params), {
    method: 'PUT',
    headers: { 'X-Soundkeep': '1' },
    body: sample,
  })
  assert(upload.ok, await upload.text())
  await click('Check for updates')
  await click('Podcasts')
  await button(show.title).waitFor()
  await snap('favorites')
  assert.equal(transfers, 0)
  await click(show.title)
  await button('Download ' + episode.title).waitFor()
  await snap('episodes')
  // Lose just the tailnet, then use paired credentials and public hosts.
  const block = (route) => route.abort('failed')
  const pattern = url + '/api/v1/**'
  if (isWebKit) await page.evaluate(() => (sessionStorage.tailnetDown = 'yes'))
  else await context.route(pattern, block)
  await click('Settings')
  await click('Check for updates')
  await button('Server unavailable').waitFor()
  await page.reload()
  await button('Server unavailable').waitFor()
  await page.getByRole('button', { name: /Podcast Index/ }).getByText('Connected').waitFor()
  await click('Podcasts')
  await click('Podcasts')
  const query = page.getByPlaceholder('Search podcasts or paste RSS')
  await query.fill('City')
  const signed =
    !isWebKit &&
    page.waitForRequest((req) => req.url().includes('search/byterm') && req.method() === 'GET')
  await click('Search')
  if (isWebKit) await page.waitForFunction(() => window.searchHeaders)
  const headers = isWebKit ? await page.evaluate(() => window.searchHeaders) : (await signed).headers()
  assert.equal(headers['x-auth-key'], 'fixture')
  assert(headers.authorization)
  assert(!JSON.stringify(headers).includes('fixture-secret'))
  await page.locator('.rowbody').filter({ hasText: show.title }).first().click()
  await button('Download ' + episode.title).waitFor()
  await click('Download ' + episode.title)
  await button('Remove download ' + episode.title).waitFor()
  await click('Options for ' + episode.title)
  await click('Star episode')
  await click('Podcasts')
  await click('Search Apple Podcasts')
  await page.locator('.rowbody').filter({ hasText: 'Harbor Radio' }).click()
  await button('Download On the quay').waitFor()
  assert.equal(transfers, 1)
  if (isWebKit) await page.evaluate(() => sessionStorage.removeItem('tailnetDown'))
  else await context.unroute(pattern, block)
  await click('Settings')
  await click('Check for updates')
  await button('Server connected').waitFor()
  await wait(async () => (await updates()).changes.some((c) => c.key.startsWith('star:')))
  await click('Library')
  await click('Uploads')
  await click('Harbor')
  await click('Download Quiet')
  await button('Remove download Quiet').waitFor()
  await page.locator('main .rowbody').first().click()
  await page.waitForFunction(() => !document.querySelector('audio').paused)
  await click('Queue')
  page.once('dialog', (dialog) => dialog.accept('Quiet hours'))
  await click('Save playlist')
  await wait(async () =>
    (await updates()).changes.some((c) => c.key.startsWith('playlist:') && c.value.tracks[0] === hash),
  )
  await click('Playlists')
  await page.getByText('Quiet hours').waitFor()
  await click('Downloads')
  await snap('library')
  await context.setOffline(true)
  await page.reload()
  await button('Device offline').waitFor()
  await button('Remove download Quiet').waitFor()
  await page.locator('main .rowbody').filter({ hasText: 'Quiet' }).click()
  await page.waitForFunction(() => !document.querySelector('audio').paused)
  await page.locator('main .rowbody').filter({ hasText: episode.title }).click()
  await click('Open now playing')
  await page.waitForFunction(
    () => !document.querySelector('audio').paused && document.querySelector('audio').currentTime > 0.1,
  )
  await snap('player')
  await click('Clip')
  await page.waitForTimeout(1100)
  await click('End clip')
  await page.getByPlaceholder('Clip title').fill('Crossing the harbor')
  await page.getByPlaceholder('Add a note (optional)').fill('Saved in airplane mode')
  await click('Save clip')
  await click('Minimize player')
  await click('Saved')
  await click('Clips')
  await button('Download Crossing the harbor').waitFor()
  assert.equal(
    (await updates()).changes.some((c) => c.key.startsWith('clip:')),
    false,
  )
  await snap('saved')
  await page.reload()
  await click('Notes')
  await page.getByText('Saved in airplane mode').waitFor()
  await click('Clips')
  // Exercise the sync access handle path used by Safari without createWritable.
  await page.evaluate(() => {
    if (globalThis.FileSystemFileHandle) delete FileSystemFileHandle.prototype.createWritable
  })
  await click('Download Crossing the harbor')
  await button('Remove download Crossing the harbor').waitFor()
  await click('Import and export')
  const download = page.waitForEvent('download')
  await click('Export JSON')
  const path = await (await download).path()
  const json = await readFile(path, 'utf8')
  const bundle = JSON.parse(json)
  assert.equal(bundle.format, 'soundkeep-podcasts')
  assert.equal(bundle.resources.notes[0].text, 'Saved in airplane mode')
  assert.equal(bundle.resources.clips.length, 1)
  assert(!json.includes('fixture-secret'))
  await page
    .locator('dialog input[type=file]')
    .setInputFiles({ name: 'soundkeep.json', mimeType: 'application/json', buffer: Buffer.from(json) })
  await click('Apply changes')
  await page.getByText('Collection imported').waitFor()
  await context.setOffline(false)
  await wait(async () =>
    (await updates()).changes.some(
      (c) => c.key.startsWith('note:') && c.value.text === 'Saved in airplane mode',
    ),
  )
  assert.equal(transfers, 1)
  await click('Settings')
  await page.getByText('Osaka Jade').waitFor()
  await page.getByRole('button', { name: /Podcast Index/ }).getByText('Connected').waitFor()
  // Publish a second build into a disposable release tree, first with a broken asset.
  const next = { ...meta, id: '1234567890abcdef', version: '9.8.7', integrity: { ...meta.integrity } }
  await cp(join(dist, meta.id), join(dist, next.id), { recursive: true })
  const file = join(dist, next.id, 'index.html')
  const html = (await readFile(file, 'utf8')).replace(
    meta.version + '+' + meta.id,
    next.version + '+' + next.id,
  )
  await writeFile(file, html)
  await writeFile(join(dist, 'current.json'), JSON.stringify(next))
  await click('Check for updates')
  await button('Update available · 9.8.7').waitFor()
  await click('Install 9.8.7 and reopen')
  await page.getByText('Incomplete download').waitFor()
  await button('v' + meta.version).waitFor()
  const indexKey = Object.keys(next.integrity).find((key) => key.replaceAll('\\', '/').endsWith('index.html'))
  next.integrity[indexKey] = createHash('sha256').update(html).digest('hex')
  await writeFile(join(dist, 'current.json'), JSON.stringify(next))
  await click('Install 9.8.7 and reopen')
  await button('v9.8.7').waitFor()
  await page.getByText('Osaka Jade').waitFor()
  await context.setOffline(true)
  await page.reload()
  await button('v9.8.7').waitFor()
  page.once('dialog', (dialog) => dialog.accept())
  await click('Restore previous version')
  await button('v' + meta.version).waitFor()
  await click('Library')
  await button('Remove download Crossing the harbor').waitFor()
  await context.setOffline(false)
  await click('Settings')
  await click('Check for updates')
  await button('Server connected').waitFor()
  await click('Saved')
  await click('Shows')
  page.once('dialog', (dialog) => dialog.accept('Night list'))
  await click('New list')
  await page.getByText('Night list').waitFor()
  await click('Select')
  await page.locator('.rowbody').filter({ hasText: show.title }).first().click()
  await click('Add 1')
  await click('Night list')
  await page.getByRole('button', { name: 'Done' }).waitFor()
  await click('Done')
  await page.getByText(show.title).first().waitFor()
  const listHead = page.locator('[data-drop=list]').first()
  await listHead.dispatchEvent('pointerdown', { clientX: 40, clientY: 220, pointerId: 1, button: 0 })
  await page.waitForTimeout(50)
  await listHead.dispatchEvent('pointermove', { clientX: 80, clientY: 280, pointerId: 1 })
  await listHead.dispatchEvent('pointerup', { clientX: 80, clientY: 280, pointerId: 1 })
  await click('Library')
  await click('Music')
  await click('Add from Files')
  const phone = silence(1)
  await page.locator('dialog input[type=file]').setInputFiles({
    name: 'Phone Song.wav',
    mimeType: 'audio/wav',
    buffer: phone,
  })
  await page.getByText(/Imported 1/).waitFor()
  const phoneFolder = page.locator('[data-drop=folder][data-drop-id="On this iPhone"]')
  await phoneFolder.click()
  await page.getByText('Phone Song').waitFor()
  await click('Select')
  await page.locator('main .rowbody').filter({ hasText: 'Phone Song' }).click()
  page.once('dialog', (dialog) => dialog.accept('On this iPhone'))
  await click('Move to')
  await page.getByText('Phone Song').waitFor()
  await context.setOffline(true)
  await page.reload()
  await click('Library')
  await phoneFolder.click()
  await page.locator('main .rowbody').filter({ hasText: 'Phone Song' }).click()
  await page.waitForFunction(() => !document.querySelector('audio').paused)
  await context.setOffline(false)
  await click('Settings')
  await click('Check for updates')
  await button('Server connected').waitFor()
  await click('Library')
  await phoneFolder.click()
  await click('Select')
  await page.locator('main .rowbody').filter({ hasText: 'Phone Song' }).click()
  await click('Upload to server')
  await page.getByText(/Uploaded 1/).waitFor()
  await click('Library')
  await page.getByPlaceholder('Find music or folders').fill('Phone Song')
  await page.getByText('Phone Song').first().waitFor()
  await click('Add from Files')
  await page.locator('dialog input[type=file]').setInputFiles({
    name: 'Phone Song.wav',
    mimeType: 'audio/wav',
    buffer: phone,
  })
  await page.getByText(/skipped 1 duplicates/).waitFor()
  for (const width of [320, 390, 768]) {
    await page.setViewportSize({ width, height: 844 })
    for (const tab of ['Podcasts', 'Library', 'Saved', 'Settings']) {
      await click(tab)
      assert(
        await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth),
        tab + ' overflow at ' + width,
      )
    }
  }
  assert.deepEqual(errors, [])
  console.log(
    'Passed mobile install, credentials, two-way sync, offline playback and clip encoding, update integrity, rollback and layout checks.',
  )
}
try {
  await run()
} catch (err) {
  console.error({ notices, transfers })
  await snap('failure').catch(() => {})
  console.error((await page.locator('body').innerText()).slice(0, 800))
  throw err
} finally {
  await browser.close()
  await close()
  await rm(dist, { recursive: true, force: true })
}
