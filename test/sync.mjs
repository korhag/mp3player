// Real stores in two isolated browser profiles. The fixture only
// listens on loopback. Simulate a lost commit response after SQLite commits.
import assert from 'node:assert/strict'
import { chromium, webkit } from 'playwright-core'
import { randomUUID } from 'node:crypto'
import { fixture, show, episode } from './fixtures.mjs'

const browser = await (process.env.BROWSER === 'webkit' ? webkit : chromium).launch()
const { url, api, close } = await fixture()
const shows = [show, { ...show, feed_url: show.feed_url + '?2', title: 'Second show' }]
const feeds = shows.map((s) => s.feed_url)
const file = (name) => ({
  format: 'soundkeep-favorites', version: 1,
  shows: shows.map(({ episodes, ...s }) => ({ ...s, secret: 'outside-schema' })),
  groups: [{ Group: { id: randomUUID(), name, shows: feeds, collapsed: false } }],
})
const clip = {
  id: randomUUID(), title: 'Crossing', modified_ms: 1, range: { start_ms: 50, end_ms: 500 },
  episode: { feed_url: episode.feed_url, guid: episode.guid },
}
const note = {
  id: randomUUID(), target: { kind: 'clip', id: clip.id }, text: 'Local annotation', modified_ms: 1,
}
const bundle = {
  format: 'soundkeep-podcasts', version: 1, favorite_shows: [], favorite_episodes: [],
  selection: [{ kind: 'clip', id: clip.id }, { kind: 'note', id: note.id }],
  resources: { shows: [{ ...show, episodes: [] }], episodes: [episode],
    notes: [note], clips: [clip], lists: [] },
}
const rows = async () => (await (await api('sync', { changes: [], since: 0, batch: randomUUID() })).json()).changes
const active = async (kind) => (await rows()).filter(({ key, value }) => key.startsWith(kind + ':') && value)
async function device(width, height) {
  const context = await browser.newContext({ viewport: { width, height }, isMobile: true, hasTouch: true })
  const page = await context.newPage()
  page.setDefaultTimeout(10000)
  page.on('pageerror', (e) => { throw e })
  await page.addInitScript(() => {
    const original = window.fetch
    window.fetch = async (url, opts) => {
      if (String(url).startsWith('/api/v1/sync/') && /outside-schema|local_path/.test(opts.body))
        throw Error('A non-portable field crossed the sync boundary')
      const result = await original(url, opts)
      if (String(url).endsWith('/sync/commit') && sessionStorage.drop) {
        delete sessionStorage.drop
        return Response.json({})
      }
      return result
    }
  })
  const button = (name) => page.getByRole('button', { name, exact: true }).first()
  const click = (name) => button(name).click()
  const toggle = () => page.getByRole('switch').click()
  const settings = async () => {
    await click('Settings')
    const more = page.getByText('Transfer or restore metadata')
    if (!(await more.evaluate((e) => e.parentElement.open))) await more.click()
  }
  const apply = async (name = 'Apply changes') => {
    await click(name)
    await page.locator('dialog').waitFor({ state: 'hidden' })
  }
  const load = async (data) => {
    await settings()
    await page.getByRole('button', { name: /Favorites.*Import or export/ }).click()
    await page.locator('dialog input[type=file]').setInputFiles({
      name: 'test.json', mimeType: 'application/json', buffer: Buffer.from(JSON.stringify(data)),
    })
    await page.getByText('Import JSON', { exact: true }).waitFor()
  }
  await page.goto(url)
  await button('Server connected').waitFor()
  await settings()
  await toggle()
  return { page, context, button, click, toggle, settings, load, apply }
}
try {
  const phone = await device(390, 844)
  const tablet = await device(820, 1180)
  await phone.load(file('Travel'))
  await phone.apply()
  await phone.load(bundle)
  await phone.apply()
  await phone.click('Export to Server')
  assert.equal((await rows()).length, 0)
  await phone.page.evaluate(() => { sessionStorage.drop = '1' })
  await phone.apply()
  await phone.page.getByRole('alert').waitFor()
  assert.equal((await active('fav')).length, 2)
  // A second edit made without a successful reply must survive the old ack.
  await phone.click('Saved')
  await phone.click('Notes')
  await phone.page.getByText('Local annotation').click()
  await phone.page.getByPlaceholder('Your note…').fill('Edited before retry')
  await phone.click('Save note')
  await phone.page.getByText('Note saved').waitFor()
  await phone.page.reload()
  await phone.page.getByText('Edited before retry').waitFor()
  await phone.settings()
  await phone.click('Export to Server')
  await phone.apply()
  assert.equal((await active('clip')).length, 1)
  assert.equal((await active('note')).length, 1)
  assert.equal((await active('note'))[0].value.text, 'Edited before retry')
  assert(!JSON.stringify(await rows()).includes('outside-schema'))

  await tablet.context.setOffline(true)
  await tablet.load(file('Science'))
  await tablet.apply()
  await tablet.load({ ...bundle, resources: { ...bundle.resources, clips: [{ ...clip,
    range: { start_ms: 90, end_ms: 900 } }], notes: [{ ...note, text: 'Tablet annotation' }] } })
  await tablet.apply()
  await tablet.page.reload()
  await tablet.button('Device offline').waitFor()
  await tablet.context.setOffline(false)
  await tablet.button('Server connected').waitFor()
  await tablet.settings()
  await tablet.click('Sync Now')
  await tablet.page.getByText('Keep local group').first().waitFor()
  assert.equal(await tablet.page.getByText('Keep local group').count(), 2)
  assert.equal(await tablet.page.locator('dialog button[aria-pressed="true"]').count(), 2)
  await tablet.click('Review later')
  assert.equal((await active('note')).length, 1)
  await tablet.click('Sync Now')
  await tablet.click('Keep local group')
  await tablet.click('Apply to all remaining conflicts of this type')
  assert.equal(await tablet.page.locator('dialog button[aria-pressed="true"]').count(), 4)
  assert(await tablet.page.locator('dialog').evaluate((d) => d.scrollWidth <= d.clientWidth))
  await tablet.apply()
  assert.equal((await rows()).find((c) => c.key === 'groups').value[0].Group.name, 'Science')
  const clips = await active('clip'), notes = await active('note')
  assert.equal(clips.length, 2)
  assert.equal(notes.length, 2)
  assert.equal(new Set(notes.map((n) => n.value.target.id)).size, 2)
  // Change different fields offline. Import may update the device only.
  // Its retained local part must reach the server on the following sync.
  await phone.click('Saved')
  await phone.click('Clips')
  await phone.click('Options for Crossing')
  await phone.click('Edit clip')
  await phone.page.getByPlaceholder('Clip title').fill('Renamed on phone')
  await phone.click('Save clip')
  await phone.page.getByText('Clip saved').waitFor()
  const update = {
    mode: 'sync', since: 0, batch: randomUUID(), known: [],
    changes: [{ key: 'clip:' + clip.id, base: clip,
      value: { ...clip, range: { ...clip.range, end_ms: 770 }, modified_ms: 2 } }],
  }
  const { token } = await (await api('sync/preview', update)).json()
  assert((await api('sync/commit', { ...update, token, decisions: {}, confirmRemovals: false })).ok)
  await phone.settings()
  await phone.click('Import from Server')
  await phone.apply()
  const current = async () => (await active('clip')).find((c) => c.value.id === clip.id).value
  assert.equal((await current()).title, 'Crossing')
  await phone.click('Sync Now')
  await phone.apply()
  assert.equal((await current()).title, 'Renamed on phone')
  assert.equal((await current()).range.end_ms, 770)
  await phone.click('Podcasts')
  await phone.button('Science').waitFor()
  await phone.click('Saved')
  await phone.click('Notes')
  await phone.page.getByText('Tablet annotation').waitFor()
  await phone.page.getByText('Edited before retry').waitFor()
  await phone.settings()
  phone.page.once('dialog', (d) => d.accept())
  await phone.page.getByRole('button', { name: /Restore metadata/ }).nth(1).click()
  await phone.page.getByText(/Metadata restored/).first().waitFor()
  await phone.click('Podcasts')
  await phone.button('Travel').waitFor()
  await phone.settings()
  await phone.toggle()
  await phone.page.getByText(/added · .*updated/).first().waitFor()
  await phone.click('Podcasts')
  await phone.button('Science').waitFor()

  // An offline removal can only reach the other library after confirmation.
  await tablet.click('Saved')
  await tablet.click('Notes')
  await tablet.click('Note options')
  tablet.page.once('dialog', (d) => d.accept())
  await tablet.click('Delete note')
  await tablet.settings()
  await tablet.toggle()
  await tablet.page.getByText(/pending review/).waitFor()
  assert.equal((await active('note')).length, 2)
  await tablet.click('Sync Now')
  await tablet.page.getByRole('heading', { name: 'Confirm removals' }).waitFor()
  await tablet.apply('Apply changes and confirm removals')
  assert.equal((await active('note')).length, 1)
  console.log('Passed phone/tablet import, export, retry, offline edits, conflicts, review, removal and restore.')
} finally {
  await browser.close()
  await close()
}
