import { openDB } from 'idb'
import { useSyncExternalStore } from 'react'
import {
  makeBatch, summary, validateLinks, validatePreview, validateReceipt,
  type Change, type Choices, type Commit, type Direction, type Receipt, type Review,
} from './sync'

export type EpisodeKey = { feed_url: string; guid: string }
export type Episode = EpisodeKey & {
  title: string
  duration_secs: number
  audio_url: string
  published_secs?: number | null
}
export type Show = {
  feed_url: string
  title: string
  author: string
  description: string
  image_url?: string | null
  episodes: Episode[]
}
export type Group =
  | { Show: string; Group?: never }
  | { Group: { id?: string; name: string; shows: string[]; collapsed: boolean }; Show?: never }
export type Clip = {
  id: string
  title: string
  episode: EpisodeKey
  range: { start_ms: number; end_ms: number }
  modified_ms: number
}
export type Target = { kind: 'episode'; id: EpisodeKey } | { kind: 'clip'; id: string }
export type Item = Target | { kind: 'note'; id: string } | { kind: 'show'; id: string }
export type Note = { id: string; text: string; target: Target; modified_ms: number }
export type List = { id: string; name: string; members: Item[]; modified_ms: number }
export type Playlist = { id: string; name: string; tracks: string[]; modified_ms: number }
export type Progress = { played: boolean; seconds: number }
export type Track = {
  hash: string
  path: string
  title: string
  artist: string
  album: string
  seconds: number
  cover?: string
}
export type Entry = {
  id: string
  title: string
  artist: string
  url: string
  art?: string | null
  duration: number
  episode?: Episode
  clip?: Clip
}
export type Download = {
  entry: Entry
  file: string
  size: number
  type: string
  imported?: boolean
  verified?: boolean
  filename?: string
  folder?: string
  track?: Track
}
export type Credentials = { apiKey: string; secret: string }
type Release = { version: string; id: string; library?: string; sync?: number }
declare const __THEMES__: Record<
  string,
  { label: string; dark: boolean; colors: Record<string, string> }
>
export const themes = __THEMES__
export const [version, build] = document
  .querySelector('meta[name=soundkeep]')!
  .getAttribute('content')!
  .split('+')
export const uid = () => crypto.randomUUID()
export const episodeId = (e: EpisodeKey) => JSON.stringify([e.feed_url, e.guid])
export const keyOf = ({ feed_url, guid }: EpisodeKey) => ({ feed_url, guid })
export const itemKey = (i: Item) => i.kind + ':' + (i.kind === 'episode' ? episodeId(i.id) : i.id)
const records = new Map<string, unknown>()
const pending = new Map<string, Change>()
let libraryId: string | undefined
let rev = 0,
  cycle = 0,
  timeout = 0,
  busy = false,
  started = false
const events = new EventTarget()
const subscribe = (fn: () => void) => {
  events.addEventListener('update', fn)
  return () => events.removeEventListener('update', fn)
}
export const useStore = () => useSyncExternalStore(subscribe, () => cycle)
export function notify() {
  cycle++
  events.dispatchEvent(new Event('update'))
}
export const state = {
  connected: false,
  checked: false,
  lastSync: 0,
  checking: false,
  syncError: '',
  syncPhase: '',
  syncOutcome: '',
  reviewCount: 0,
  automatic: true,
  backups: [] as number[],
  update: null as Release | null,
  offlineReady: false,
  previous: false,
  credentials: null as Credentials | null,
  podcastStatus: 'Not configured' as 'Not configured' | 'Verifying' | 'Connected' | 'Connection failed',
  podcastDetail: '',
  message: '',
  library: [] as Track[],
  downloads: {} as Record<string, Download>,
  waiting: [] as Entry[],
  refresh: [] as string[],
  prefs: {
    imports: [] as Item[],
    theme: 'MatteBlack',
    back: 15,
    forward: 30,
    tab: 'Podcasts',
    selected: '',
    section: 'Music',
    order: [] as number[],
    queue: [] as Entry[],
    index: 0,
    position: 0,
    playbackId: '',
    shuffle: false,
    repeat: 0,
    playlists: [] as { name: string; entries: Entry[] }[],
    collapsed: {} as Record<string, boolean>,
    folders: [] as string[],
  },
}
let messageTimer = 0
export function toast(s: unknown) {
  state.message = s instanceof Error ? s.message : String(s)
  notify()
  clearTimeout(messageTimer)
  messageTimer = window.setTimeout(() => {
    state.message = ''
    notify()
  }, 4500)
}
export const db = openDB('soundkeep', 1, {
  upgrade(db) {
    for (const name of ['records', 'pending', 'meta', 'audio']) db.createObjectStore(name)
  },
})
export const count = () => pending.size
export function get<T>(key: string) {
  return records.get(key) as T | undefined
}
export function all<T>(type: string) {
  return [...records].filter(([k]) => k.startsWith(type + ':')).map(([, v]) => v as T)
}
export const show = (id: string) => get<Show>('fav:' + id) || get<Show>('show:' + id)
export const findEpisode = (e: EpisodeKey) =>
  get<Episode>('episode:' + episodeId(e)) || show(e.feed_url)?.episodes.find((a) => a.guid === e.guid)
export const progress = (url: string) =>
  get<Progress>('progress:' + url) || { played: false, seconds: 0 }
export function groups(): Group[] {
  const available = new Set(all<Show>('fav').map((s) => s.feed_url))
  const result: Group[] = []
  for (const row of get<Group[]>('groups') || []) {
    if (row.Group) {
      const shows = row.Group.shows.filter((f) => available.delete(f))
      if (shows.length) result.push({ Group: { ...row.Group, shows } })
    } else if (available.delete(row.Show)) result.push(row)
  }
  return result.concat([...available].map((Show) => ({ Show })))
}
export const trackEntry = (t: Track): Entry => ({
  id: t.hash,
  title: t.title,
  artist: t.artist || t.album || 'Music',
  art: t.cover ? '/api/v1/cover/' + t.hash : null,
  url: '/api/v1/audio/' + t.hash,
  duration: t.seconds,
})
export const imported = (d: Download) => !!d.imported
export const localTrack = (d: Download): Track =>
  d.track || {
    hash: d.entry.id,
    path: (d.folder || 'On this iPhone') + '/' + (d.filename || d.entry.title),
    title: d.entry.title,
    artist: d.entry.artist,
    album: '',
    seconds: d.entry.duration,
  }
export const localEntry = (d: Download): Entry => ({
  ...d.entry,
  url: d.entry.url || '',
})
export function localLibrary() {
  return Object.values(state.downloads)
    .filter(imported)
    .map((d) => ({ ...localTrack(d), path: (d.folder || 'On this iPhone') + '/' + (d.filename || d.entry.title) }))
}
export const onServer = (id: string) => state.library.some((t) => t.hash === id)
export const episodeEntry = (e: Episode, s = show(e.feed_url), clip?: Clip): Entry => ({
  id: clip ? 'clip:' + clip.id : 'episode:' + episodeId(e),
  title: clip?.title || e.title,
  artist: s?.title || 'Podcast',
  url: e.audio_url,
  art: s?.image_url,
  duration: clip ? (clip.range.end_ms - clip.range.start_ms) / 1000 : e.duration_secs,
  episode: e,
  clip,
})
export const source = (s: Show, e: Episode) => ({
  ['show:' + s.feed_url]: { ...s, episodes: [] },
  ['episode:' + episodeId(e)]: e,
})
export function save(key: 'library' | 'prefs' | 'downloads' | 'waiting' | 'refresh', render = true) {
  if (render) notify()
  return db.then((d) => d.put('meta', state[key], key)).catch(toast)
}
export function navigate(tab: string, section?: string) {
  state.prefs.tab = tab
  if (tab === 'Podcasts' && section !== undefined) state.prefs.selected = section
  if (tab === 'Library' && section) state.prefs.section = section
  save('prefs')
  document.querySelector('main')?.scrollTo(0, 0)
}
export function entryShow(e: Entry) {
  if (!e.episode) return
  return (
    show(e.episode.feed_url) || {
      feed_url: e.episode.feed_url,
      title: e.artist,
      author: '',
      image_url: e.art,
      description: '',
      episodes: [],
    }
  )
}
let writes = Promise.resolve()
function putLocal({ key, value }: Change) {
  if (value === null) records.delete(key)
  else records.set(key, value)
  if (key.startsWith('clip:'))
    window.dispatchEvent(new CustomEvent('soundkeep-clip', { detail: { key, value } }))
}
export function edit(patch: Record<string, unknown>) {
  const changes = Object.entries(patch)
    .filter(([key, value]) => JSON.stringify(records.get(key) ?? null) !== JSON.stringify(value))
    .map(([key, value]) => ({
      key, value, op: uid(),
      // Keep the last acknowledged value through any number of offline edits.
      base: pending.has(key) ? pending.get(key)?.base : records.get(key) ?? null,
    }))
  if (!changes.length) return
  for (const c of changes) {
    putLocal(c)
    pending.set(c.key, c)
  }
  notify()
  const saved = writes
    .then(async () => {
      const d = await db
      const tx = d.transaction(['records', 'pending'], 'readwrite')
      for (const c of changes) {
        tx.objectStore('pending').put(c, c.key)
        if (c.value === null) tx.objectStore('records').delete(c.key)
        else tx.objectStore('records').put(c.value, c.key)
      }
      await tx.done
      if (state.connected && state.automatic) {
        clearTimeout(timeout)
        timeout = window.setTimeout(check, 400)
      }
    })
  writes = saved.catch(() => {
    state.syncError = 'Could not save changes to this device. Check storage and retry.'
    toast(state.syncError)
  })
  return saved
}
export async function flush() {
  await writes
  await (await db).put('meta', state.prefs, 'prefs')
}
export async function request(path: string, data?: unknown, ms = 25000, signal?: AbortSignal) {
  const controller = new AbortController()
  const abort = () => controller.abort()
  signal?.addEventListener('abort', abort, { once: true })
  const timer = setTimeout(abort, ms)
  try {
    const res = await fetch('/api/v1/' + path, {
      method: data ? 'POST' : 'GET',
      headers: { 'X-Soundkeep': '1', 'Content-Type': 'application/json' },
      body: data ? JSON.stringify(data) : undefined,
      cache: 'no-store',
      signal: controller.signal,
    })
    if (!res.ok) throw Object.assign(
      Error((await res.json().catch(() => null))?.error || 'Server unavailable'), { status: res.status },
    )
    return res
  } finally {
    clearTimeout(timer)
  }
}
type Backup = {
  rows: Map<string, unknown>
  edits: Map<string, Change>
  revision: number
  library?: string
}
function backupText(b: Backup) {
  return JSON.stringify([b.revision, b.library, [...b.rows], [...b.edits]])
}
// Read back the saved copy before replacing metadata. Keep several generations
// so that a subsequent automatic sync cannot immediately overwrite recovery.
export async function backup() {
  await writes
  const d = await db
  const date = Math.max(Date.now(), (state.backups[0] || 0) + 1)
  const previous = state.backups
  const saved = [date, ...previous.slice(0, 2)]
  const snapshot: Backup = {
    rows: new Map(records), edits: new Map(pending), revision: rev, library: libraryId,
  }
  const key = 'backup:' + date
  const tx = d.transaction('meta', 'readwrite')
  tx.store.put(snapshot, key)
  tx.store.put(saved, 'backups')
  for (const old of previous.slice(2)) tx.store.delete('backup:' + old)
  await tx.done
  const read = await d.get('meta', key)
  if (!read || backupText(read) !== backupText(snapshot)) throw Error('Could not verify metadata backup.')
  state.backups = saved
  notify()
}
export async function automatic(on: boolean) {
  await (await db).put('meta', on, 'automatic')
  state.automatic = on
  notify()
  if (on) check()
}
export async function restoreBackup(date: number) {
  if (busy) throw Error('Wait for sync to finish.')
  busy = state.checking = true
  try {
    const d = await db
    const snapshot: Backup = await d.get('meta', 'backup:' + date)
    if (!(snapshot?.rows instanceof Map) || !(snapshot.edits instanceof Map))
      throw Error('Backup is unavailable.')
    await backup()
    await writes
    const tx = d.transaction(['records', 'pending', 'meta'], 'readwrite')
    tx.objectStore('records').clear()
    tx.objectStore('pending').clear()
    for (const [key, value] of snapshot.rows) tx.objectStore('records').put(value, key)
    for (const [key, c] of snapshot.edits) tx.objectStore('pending').put(c, key)
    const meta = tx.objectStore('meta')
    meta.put(false, 'automatic')
    meta.put(snapshot.revision, 'rev')
    meta.put(snapshot.library, 'libraryId')
    meta.delete('commit')
    meta.delete('lastSync')
    meta.delete('reviewCount')
    await tx.done
    for (const key of records.keys()) if (!snapshot.rows.has(key)) putLocal({ key, value: null })
    for (const [key, value] of snapshot.rows) putLocal({ key, value })
    pending.clear()
    for (const [key, c] of snapshot.edits) pending.set(key, c)
    state.automatic = false
    state.reviewCount = state.lastSync = 0
    libraryId = snapshot.library
    rev = snapshot.revision
    state.syncError = ''
    state.syncOutcome = 'Metadata restored. Automatic sync is paused.'
    toast(state.syncOutcome)
  } finally {
    busy = state.checking = false
    notify()
  }
}

type Attempt = {
  body: Commit
  library: string
  ops: Map<string, string | undefined>
  removals: Set<string>
}
function phase(message: string) {
  state.syncPhase = message
  notify()
}
async function send(attempt: Attempt) {
  const { body, library, ops } = attempt
  const d = await db
  phase('Applying changes…')
  let result: Receipt
  try {
    result = await (await request('sync/commit', body)).json()
    validateReceipt(result, { ...body, library }, attempt.removals)
  } catch (err) {
    // A stale preview is a definite refusal. If the reply was lost, retry
    // this exact batch instead of generating a second set of decisions.
    if ((err as {status?: number}).status === 409) await d.delete('meta', 'commit')
    throw err
  }
  await writes
  const acknowledged = new Set(result.accepted)
  const unchanged = (key: string) => pending.get(key)?.op === ops.get(key)
  const apply = result.changes.filter(({ key }) => unchanged(key))
  try {
    validateLinks(records, apply)
  } catch (err) {
    // A concurrent local deletion may invalidate an otherwise valid response.
    // Keep the cursor and edits intact, and compare again on the next check.
    await d.delete('meta', 'commit')
    throw err
  }
  const tx = d.transaction(['meta', 'pending', 'records'], 'readwrite')
  // A newer local edit of an acknowledged outgoing value now starts from
  // that value. For a concurrent remote change retain the older common base
  // so that the next preview still sees both edits.
  const inbound = new Set(result.changes.map((c) => c.key))
  const baseline = new Map((result.baseline || []).map((c) => [c.key, c.value]))
  const outgoing: Change[] = []
  const rebased: Change[] = []
  for (const { key, value } of body.changes) {
    const latest = pending.get(key)
    if (latest && acknowledged.has(key) && !unchanged(key) && !inbound.has(key)) {
      const next = { ...latest, base: value }
      tx.objectStore('pending').put(next, key)
      rebased.push(next)
    }
  }
  for (const { key, value } of apply) {
    const base = baseline.get(key)
    // Import cannot push our part of a compatible merge. Queue the
    // difference against the actual server value for the next two-way sync.
    if (body.mode === 'import' && JSON.stringify(base) !== JSON.stringify(value)) {
      const next = { key, value, base, op: uid() }
      outgoing.push(next)
      tx.objectStore('pending').put(next, key)
    } else acknowledged.add(key)
    if (value === null) tx.objectStore('records').delete(key)
    else tx.objectStore('records').put(value, key)
  }
  for (const key of acknowledged)
    if (unchanged(key)) tx.objectStore('pending').delete(key)
  const meta = tx.objectStore('meta')
  const now = Date.now()
  meta.delete('commit')
  meta.delete('batch')
  meta.put(result.rev, 'rev')
  meta.put(result.library, 'libraryId')
  meta.put(result.pending, 'reviewCount')
  if (body.mode === 'sync' && !result.pending) meta.put(now, 'lastSync')
  await tx.done
  for (const change of apply) if (unchanged(change.key)) putLocal(change)
  for (const c of outgoing) if (unchanged(c.key)) pending.set(c.key, c)
  for (const key of acknowledged) if (unchanged(key)) pending.delete(key)
  for (const c of rebased) if (pending.get(c.key)?.op === c.op) pending.set(c.key, c)
  libraryId = result.library
  rev = result.rev
  if (body.mode === 'sync' && !result.pending) state.lastSync = now
  state.reviewCount = result.pending
  state.syncError = ''
  const outcome = [result.added + ' added', result.updated + ' updated',
    ...(result.removed ? [result.removed + ' removed'] : []),
    ...(result.pending ? [result.pending + ' need review'] : [])].join(' · ')
  if (result.added || result.updated || result.removed || result.pending)
    state.syncOutcome = outcome
  notify()
  return outcome
}
async function plan(mode: Direction, manual = false): Promise<Review> {
  const retry: Attempt | undefined = await (await db).get('meta', 'commit')
  if (retry) {
    try {
      await send(retry)
    } catch (err) {
      if ((err as { status?: number }).status !== 409) throw err
    }
  }
  await writes
  phase('Comparing metadata…')
  const ops = new Map([...pending].map(([key, c]) => [key, c.op]))
  async function compare(reconnect: boolean) {
    const batch = makeBatch(mode, rev, libraryId, records, pending, reconnect)
    const preview = await (await request('sync/preview', batch)).json()
    validatePreview(preview, batch)
    return { request: batch, preview, ops, reconnect }
  }
  try {
    return await compare(false)
  } catch (err) {
    if ((err as { status?: number }).status !== 409) throw err
    if (!manual || mode !== 'sync')
      throw Error('Server history changed. Use Sync Now to review before reconnecting.')
    // The old cursor has no meaning in a different library. Merge both
    // snapshots as first contact and adopt the new ID only after approval.
    return compare(true)
  }
}
async function applyReview(review: Review, decisions: Choices, manual: boolean) {
  const { request: batch, preview } = review
  const attempt: Attempt = {
    body: { ...batch, token: preview.token, decisions,
      confirmRemovals: manual && preview.removals.length > 0 },
    library: preview.library,
    ops: review.ops,
    removals: new Set(preview.removals.filter((r) => r.target === 'local').map((r) => r.key)),
  }
  if (review.reconnect || (preview.metadata !== false && (preview.added || preview.updated)) ||
      (manual && (preview.conflicts.length || preview.removals.length))) {
    phase('Backing up metadata…')
    await backup()
  }
  // Compare again after the user review and backup. A stale answer must
  // never be used to acknowledge an edit made during the preview.
  for (const [key, change] of pending) {
    if (!key.startsWith('progress:') && change.op !== review.ops.get(key))
      throw Error('Your library changed. Review the latest changes and try again.')
  }
  await (await db).put('meta', attempt, 'commit')
  return send(attempt)
}
async function sync() {
  const review = await plan('sync')
  const p = review.preview
  if (p.metadata !== false && (p.added || p.updated)) {
    phase(summary(p))
    toast('Sync · ' + summary(p))
    await new Promise((resolve) => setTimeout(resolve, 750))
    if (!state.automatic || !state.connected) return
  }
  await applyReview(review, {}, false)
}
let reviewing = false
export function closeReview() {
  reviewing = false
}
export async function reviewSync(mode: Direction) {
  if (busy) throw Error('Wait for sync to finish.')
  busy = state.checking = reviewing = true
  state.syncError = ''
  try {
    const review = await plan(mode, true)
    state.connected = true
    return review
  } catch (err) {
    reviewing = false
    state.syncError = (err as Error).message
    throw err
  } finally {
    busy = state.checking = false
    phase('')
  }
}
export async function confirmSync(review: Review, decisions: Choices) {
  if (busy) throw Error('Wait for sync to finish.')
  busy = state.checking = true
  state.syncError = ''
  try {
    const result = await applyReview(review, decisions, true)
    state.syncOutcome = result
    toast(result)
  } catch (err) {
    state.syncError = (err as Error).message
    throw err
  } finally {
    busy = state.checking = reviewing = false
    phase('')
    if (state.automatic && !state.syncError) window.setTimeout(check, 400)
  }
}
let catalog = ''
let checkingWorker = false
async function setupWorker() {
  if (checkingWorker || state.offlineReady || !('serviceWorker' in navigator)) return
  checkingWorker = true
  try {
    const sw = navigator.serviceWorker
    if (!sw.controller) await sw.register('/sw.js', { updateViaCache: 'none' })
    const r = await worker('clean')
    state.offlineReady = true
    state.previous = !!r.previous
    notify()
  } catch {
    state.offlineReady = false
  } finally {
    checkingWorker = false
    notify()
  }
}
export async function check() {
  if (busy || !started || reviewing) return
  state.checking = busy = true
  phase('Checking server…')
  try {
    const release: Release = await (await request('health', undefined, 4000)).json()
    if (!release.id) throw Error('Server unavailable')
    state.update = release.id !== build ? release : null
    state.connected = true
    state.checked = true
    notify()
    setupWorker()
    const jobs: Promise<void>[] = []
    if (state.automatic) {
      if (release.sync !== 2) state.syncError = 'Update your Soundkeep server to sync safely.'
      else jobs.push(sync())
    }
    if (!catalog || catalog !== release.library)
      jobs.push(
        (async () => {
          const library = await (await request('library')).json()
          if (!Array.isArray(library)) throw Error('Cannot read music library')
          await (await db).put('meta', library, 'library')
          state.library = library
          catalog = release.library || ''
        })(),
      )
    const outcomes = await Promise.allSettled(jobs)
    for (const r of outcomes) if (r.status === 'rejected') state.syncError = r.reason.message
    window.dispatchEvent(new Event('soundkeep-online'))
  } catch {
    state.connected = false
  } finally {
    state.checked = true
    state.checking = busy = false
    phase('')
    if (state.automatic && state.connected && !state.syncError && !state.reviewCount && pending.size) {
      clearTimeout(timeout)
      timeout = window.setTimeout(check, 450)
    }
  }
}
export async function credentials(keys: Credentials | null) {
  const d = await db
  if (!keys) await d.delete('meta', 'auth')
  else {
    const key = await crypto.subtle.generateKey({ name: 'AES-GCM', length: 256 }, false, [
      'encrypt',
      'decrypt',
    ])
    const iv = crypto.getRandomValues(new Uint8Array(12))
    const data = await crypto.subtle.encrypt(
      { name: 'AES-GCM', iv },
      key,
      new TextEncoder().encode(JSON.stringify(keys)),
    )
    await d.put('meta', { key, iv, data }, 'auth')
  }
  state.credentials = keys
}
export async function worker(type: string) {
  const sw = await Promise.race([
    navigator.serviceWorker.ready,
    new Promise<never>((_, reject) => setTimeout(() => reject(Error('Offline setup timed out')), 35000)),
  ])
  const channel = new MessageChannel()
  return new Promise<{ previous: boolean }>((ok, fail) => {
    const timer = setTimeout(() => fail(Error('Update timed out')), 60000)
    channel.port1.onmessage = ({ data }) => {
      clearTimeout(timer)
      if (data.error) fail(Error(data.error))
      else ok(data)
    }
    sw.active!.postMessage({ type, id: state.update?.id }, [channel.port2])
  })
}
export async function init() {
  const d = await db
  for (const key of ['prefs', 'downloads', 'library', 'waiting', 'lastSync', 'refresh', 'automatic', 'backups', 'reviewCount'] as const) {
    const stored = await d.get('meta', key)
    if (stored !== undefined)
      Object.assign(state, { [key]: key === 'prefs' ? { ...state.prefs, ...stored } : stored })
  }
  rev = (await d.get('meta', 'rev')) || 0
  libraryId = await d.get('meta', 'libraryId')
  const tx = d.transaction('records')
  const [keys, values] = await Promise.all([tx.store.getAllKeys(), tx.store.getAll()])
  keys.forEach((k, i) => records.set(String(k), values[i]))
  for (const c of await d.getAll('pending')) pending.set(c.key, c)
  // Older installs kept loose JSON selections only in preferences. Leave
  // that copy intact until their first successful metadata sync.
  if (!records.has('imports') && !pending.has('imports') && state.prefs.imports.length)
    edit({ imports: state.prefs.imports })
  state.waiting = state.waiting.filter((entry) => !state.downloads[entry.id])
  const auth = await d.get('meta', 'auth')
  if (auth)
    try {
      state.credentials = JSON.parse(
        new TextDecoder().decode(
          await crypto.subtle.decrypt({ name: 'AES-GCM', iv: auth.iv }, auth.key, auth.data),
        ),
      )
    } catch {
      state.podcastStatus = 'Connection failed'
      state.podcastDetail = 'Pair Podcast Index again in Settings.'
      toast(state.podcastDetail)
    }
  started = true
  if (!themes[state.prefs.theme]) state.prefs.theme = 'MatteBlack'
  setupWorker()
  navigator.storage?.persist?.().catch(() => false)
  window.addEventListener('online', check)
  window.addEventListener('offline', () => {
    state.checked = true
    state.connected = false
    notify()
  })
  document.addEventListener('visibilitychange', () => {
    if (!document.hidden) check()
  })
  setInterval(() => {
    if (!document.hidden) check()
  }, 30000)
  check()
}
