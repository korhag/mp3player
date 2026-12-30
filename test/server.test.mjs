import { test } from 'node:test'
import assert from 'node:assert/strict'
import { createHash, randomUUID } from 'node:crypto'
import { mkdtemp, writeFile, readFile, mkdir, symlink, rm, rename } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { openStore } from '../server/store.mjs'
import { library } from '../server/media.mjs'
import { publicAddress } from '../server/podcast.mjs'
import { fixture, show, silence, episode, feed_url } from './fixtures.mjs'
const hash = (bytes) => createHash('sha256').update(bytes).digest('hex')
test('assets and API require the configured owner, host and origin', async (t) => {
  const f = await fixture({ localTest: false, origin: 'https://example.test.ts.net:8443' })
  t.after(f.close)
  assert.equal((await fetch(f.url)).status, 403)
  assert.equal(
    (await fetch(f.url + '/api/v1/library', { headers: { 'tailscale-user-login': 'test' } })).status,
    403,
  )
  const local = await fixture()
  t.after(local.close)
  assert.equal((await fetch(local.url + '/api/v1/sync', { method: 'POST' })).status, 403)
  assert.equal(
    (await fetch(local.url + '/api/v1/library', { headers: { origin: 'https://elsewhere.example' } }))
      .status,
    403,
  )
  assert.equal((await fetch(local.url + '/package.json')).status, 404)
})
test('pairing codes expire on use or too many attempts and stay out of sync', async (t) => {
  const f = await fixture()
  t.after(f.close)
  const secret = { apiKey: 'example', secret: 'no-real-credentials' }
  const share = async () => (await f.api('pair', secret)).json()
  const pair = await share()
  assert.match(pair.code, /^\d{8}$/)
  assert.deepEqual(await (await f.api('pair', pair)).json(), secret)
  assert.equal((await f.api('pair', pair)).status, 403)
  const newer = await share()
  for (let i = 0; i < 5; i++) assert.equal((await f.api('pair', { code: 'bad' })).status, 403)
  assert.equal((await f.api('pair', newer)).status, 403)
  const r = await (await f.api('sync', { since: 0, batch: 'initial', changes: [] })).json()
  assert.deepEqual(r, { rev: 0, changes: [] })
})
test('desktop and phone record shapes converge without paths, duplicated batches or lost notes', async (t) => {
  const f = await fixture()
  t.after(f.close)
  const note = {
    id: randomUUID(),
    target: { kind: 'episode', id: { feed_url, guid: episode.guid } },
    modified_ms: 100,
    text: 'Original',
  }
  const key = 'note:' + note.id
  const batch = {
    since: 0,
    batch: 'desktop',
    changes: [
      {
        key: 'fav:' + feed_url,
        value: { ...show, episodes: [{ ...episode, local_path: '/private/test.wav' }] },
      },
      { key, value: note },
    ],
  }
  const first = await (await f.api('sync', batch)).json()
  assert.equal(first.rev, 2)
  assert(!JSON.stringify(first).includes('/private/'))
  assert(!('feed_url' in first.changes[0].value.episodes[0]))
  assert.deepEqual(await (await f.api('sync', batch)).json(), first)
  const late = { since: 0, batch: 'late', changes: [{ key, value: { ...note, text: 'Phone edit' } }] }
  const recovered = await (await f.api('sync', late)).json()
  assert.equal(recovered.changes.length, 3)
  assert.match(recovered.changes[2].value.text, /Phone edit/)
  assert.deepEqual(await (await f.api('sync', late)).json(), recovered)
  const remove = await (
    await f.api('sync', { since: 3, batch: 'delete', changes: [{ key, value: null }] })
  ).json()
  assert.equal(remove.changes[0].value, null)
  assert.equal((await f.api('sync', { since: 100, batch: 'out-of-date', changes: [] })).status, 409)
})
test('invalid portable data cannot break the desktop collection or leak credentials', async (t) => {
  const f = await fixture()
  t.after(f.close)
  const change = (value) =>
    f.api('sync', { since: 0, batch: randomUUID(), changes: [{ key: 'fav:' + feed_url, value }] })
  for (const value of [
    { ...show, episodes: [{ ...episode, duration_secs: -1 }] },
    { ...show, description: [] },
    { ...show, episodes: [{ ...episode, published_secs: 'yesterday' }] },
  ]) {
    assert.equal((await change(value)).status, 400)
  }
  const result = await (await change({ ...show, secret: 'never shared', apiKey: 'never shared' })).json()
  assert.equal(result.rev, 1)
  assert(!JSON.stringify(result).includes('never shared'))
})
test('offline delete beats stale edits, invalid batches roll back, playlist order survives', (t) => {
  const { db, sync } = openStore(':memory:')
  t.after(() => db.close())
  const item = {
    id: randomUUID(),
    modified_ms: 1,
    name: 'Travel',
    tracks: [hash('a'), hash('b'), hash('a')],
  }
  const key = 'playlist:' + item.id
  const push = (since, value) => sync({ since, changes: [{ key, value }], batch: randomUUID() })
  assert.deepEqual(push(0, item).changes[0].value, item)
  assert.throws(() =>
    sync({
      since: 1,
      changes: [
        { key, value: null },
        { key: 'bad', value: null },
      ],
      batch: 'bad',
    }),
  )
  assert.equal(push(1, item).rev, 1)
  push(1, null)
  const conflict = push(1, { ...item, name: 'Late' })
  assert.equal(conflict.changes[0].value, null)
  assert.match(conflict.changes[1].value.name, /Recovered/)
  assert.throws(() => push(3, { ...item, tracks: ['file:///tmp/song'] }))
})
test('resumable upload verifies bytes and serves seekable ranges', async (t) => {
  const f = await fixture()
  t.after(f.close)
  const audio = silence(1)
  const params = { path: 'Offshore/Quiet.wav', hash: hash(audio), total: audio.length }
  const put = (bytes, offset) =>
    fetch(f.url + '/api/v1/uploads?' + new URLSearchParams({ ...params, offset }), {
      method: 'PUT',
      headers: { 'X-Soundkeep': '1' },
      body: bytes,
    })
  assert.equal((await f.api('uploads', { ...params, path: '../Quiet.wav' })).status, 400)
  const version = (await (await f.api('health')).json()).library
  assert.equal((await put(audio.subarray(0, 700), 0)).status, 200)
  assert.equal((await put(audio.subarray(0, 700), 0)).status, 409)
  assert.equal((await (await f.api('uploads', params)).json()).offset, 700)
  assert.equal((await put(audio.subarray(700), 700)).status, 200)
  assert.notEqual((await (await f.api('health')).json()).library, version)
  const tracks = await (await f.api('library')).json()
  assert.equal(tracks[0].title, 'Quiet')
  const media = f.url + '/api/v1/audio/' + params.hash
  const slice = await fetch(media, { headers: { range: 'bytes=0-1' } })
  assert.equal(slice.status, 206)
  assert.equal(slice.headers.get('Content-Range'), 'bytes 0-1/' + audio.length)
  assert.equal(await slice.text(), 'RI')
  assert.equal(
    (await fetch(media, { method: 'HEAD' })).headers.get('Content-Length'),
    String(audio.length),
  )
  assert.equal((await fetch(media, { headers: { range: 'bytes=90000-' } })).status, 416)
  assert.equal(
    (await fetch(media, { headers: { range: 'bytes=-12' } })).headers.get('Content-Length'),
    '12',
  )
  const open = await fetch(media, { headers: { range: 'bytes=2-' } })
  assert.equal(open.status, 206)
  assert.equal(open.headers.get('Content-Range'), 'bytes 2-' + (audio.length - 1) + '/' + audio.length)
  assert.equal((await open.arrayBuffer()).byteLength, audio.length - 2)
  const back = await fetch(media, { headers: { range: 'bytes=0-3' } })
  assert.equal(await back.text(), 'RIFF')
})
test('mobile uploads skip known hashes and refuse path collisions', async (t) => {
  const f = await fixture()
  t.after(f.close)
  const audio = silence(1)
  const other = silence(2)
  const first = { path: 'iPhone/Quiet.wav', hash: hash(audio), total: audio.length, keep: true }
  assert.equal((await f.api('uploads', first)).status, 200)
  const put = await fetch(
    f.url + '/api/v1/uploads?' + new URLSearchParams({ ...first, offset: 0, keep: '1' }),
    { method: 'PUT', headers: { 'X-Soundkeep': '1' }, body: audio },
  )
  assert.equal(put.status, 200)
  const again = await (await f.api('uploads', first)).json()
  assert.equal(again.existing, true)
  assert.equal(again.offset, audio.length)
  const clash = {
    path: 'iPhone/Quiet.wav',
    hash: hash(other),
    total: other.length,
    keep: true,
  }
  assert.equal((await f.api('uploads', clash)).status, 409)
  const desktop = { path: 'iPhone/Quiet.wav', hash: hash(other), total: other.length }
  assert.equal((await f.api('uploads', desktop)).status, 200)
  const overwrite = await fetch(
    f.url + '/api/v1/uploads?' + new URLSearchParams({ ...desktop, offset: 0 }),
    { method: 'PUT', headers: { 'X-Soundkeep': '1' }, body: other },
  )
  assert.equal(overwrite.status, 200)
  const tracks = await (await f.api('library')).json()
  assert.equal(tracks.find((t) => t.path === 'Uploads/iPhone/Quiet.wav')?.hash, hash(other))
})
test('server library scans in place, ignores links and removes stale entries', async (t) => {
  const dir = await mkdtemp(join(tmpdir(), 'soundkeep-files-'))
  const root = join(dir, 'Albums'),
    bytes = silence(1)
  await mkdir(root)
  const track = join(root, 'One.wav')
  await writeFile(track, bytes)
  try {
    await symlink(track, join(root, 'Duplicate.wav'))
  } catch (err) {
    if (err.code === 'EPERM') return
    throw err
  }
  const { db } = openStore(':memory:')
  const music = await library(db, join(dir, 'uploads'), [root])
  t.after(async () => {
    music.close()
    db.close()
    await rm(dir, { force: true, recursive: true })
  })
  await music.refresh()
  assert.deepEqual(
    music.list().map((t) => t.path),
    ['Server/Albums/One.wav'],
  )
  assert.deepEqual(await readFile(track), bytes)
  await rename(track, join(dir, 'Removed.wav'))
  await music.refresh()
  assert.deepEqual(music.list(), [])
})
test('podcast fallback only permits publicly routed addresses', () => {
  for (const address of [
    '::1',
    '::ffff:127.0.0.1',
    '192.168.0.1',
    '100.100.100.100',
    '169.254.169.254',
    '10.0.0.1',
    'fc00::1',
  ])
    assert.equal(publicAddress(address), false)
  assert(publicAddress('1.1.1.1'))
})
test('installed app, QR code and verified release match the build', async (t) => {
  const f = await fixture()
  t.after(f.close)
  const release = await (await f.api('release')).json()
  const home = await (await fetch(f.url)).text()
  assert(home.includes(release.version + '+' + release.id))
  assert(home.includes('apple-touch-icon'))
  assert(home.includes('href="/manifest.webmanifest"'))
  const manifest = await (await fetch(f.url + '/manifest.webmanifest')).json()
  assert.equal(manifest.name, 'Soundkeep')
  assert.equal(manifest.display, 'standalone')
  assert.equal(manifest.id, 'soundkeep')
  for (const key of ['start_url', 'scope']) {
    assert.equal(new URL(manifest[key], f.url).href, f.url + '/')
  }
  assert.equal((await f.api('install.png')).headers.get('content-type'), 'image/png')
  for (const [path, expected] of Object.entries(release.integrity)) {
    const res = await fetch(f.url + '/release/' + release.id + path)
    assert(res.ok)
    assert.equal(hash(new Uint8Array(await res.arrayBuffer())), expected)
  }
})
