import { openDB } from 'idb'
import { useSyncExternalStore } from 'react'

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
  | { Group: { name: string; shows: string[]; collapsed: boolean }; Show?: never }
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
type Change = { key: string; value: unknown; op?: string }
type Release = { version: string; id: string; library?: string }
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
  update: null as Release | null,
  offlineReady: false,
  previous: false,
  credentials: null as Credentials | null,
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
export function edit(patch: Record<string, unknown>) {
  const changes = Object.entries(patch)
    .filter(([key, value]) => JSON.stringify(records.get(key) ?? null) !== JSON.stringify(value))
    .map(([key, value]) => ({ key, value, op: uid() }))
  if (!changes.length) return
  for (const c of changes) {
    if (c.value === null) records.delete(c.key)
    else records.set(c.key, c.value)
    pending.set(c.key, c)
  }
  notify()
  writes = writes
    .then(async () => {
      const d = await db
      const tx = d.transaction(['records', 'pending'], 'readwrite')
      for (const c of changes) {
        tx.objectStore('pending').put(c, c.key)
        if (c.value === null) tx.objectStore('records').delete(c.key)
        else tx.objectStore('records').put(c.value, c.key)
      }
      await tx.done
      if (state.connected) {
        clearTimeout(timeout)
        timeout = window.setTimeout(check, 400)
      }
    })
    .catch(() => {
      state.syncError = 'Could not save changes to this device. Check storage and retry.'
      toast(state.syncError)
    })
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
    if (!res.ok) throw Error((await res.json().catch(() => null))?.error || 'Server unavailable')
    return res
  } finally {
    clearTimeout(timer)
  }
}
async function sync() {
  const d = await db
  await writes
  // A persisted batch survives a lost acknowledgement. Later offline edits get
  // their own op IDs, so the old reply cannot clear them.
  const batch: { batch: string; since: number; changes: Change[] } = (await d.get('meta', 'batch')) || {
    since: rev,
    batch: uid(),
    changes: [...pending.values()],
  }
  if (batch.changes.length) await d.put('meta', batch, 'batch')
  const result: { rev: number; changes: Change[] } = await (await request('sync', batch)).json()
  await writes
  const tx = d.transaction(['meta', 'pending', 'records'], 'readwrite')
  const accepted = new Map<string, string | undefined>()
  for (const c of batch.changes)
    if (pending.get(c.key)?.op === c.op) {
      tx.objectStore('pending').delete(c.key)
      accepted.set(c.key, c.op)
    }
  const apply = result.changes.filter(({ key }) => !pending.has(key) || accepted.has(key))
  for (const { key, value } of apply) {
    if (value === null) tx.objectStore('records').delete(key)
    else {
      if (key.startsWith('fav:'))
        for (const e of (value as Show).episodes) e.feed_url = (value as Show).feed_url
      tx.objectStore('records').put(value, key)
    }
  }
  tx.objectStore('meta').delete('batch')
  tx.objectStore('meta').put(result.rev, 'rev')
  tx.objectStore('meta').put(Date.now(), 'lastSync')
  await tx.done
  for (const [key, op] of accepted) if (pending.get(key)?.op === op) pending.delete(key)
  for (const { key, value } of apply)
    if (!pending.has(key)) {
      if (value === null) records.delete(key)
      else records.set(key, value)
      if (key.startsWith('clip:'))
        window.dispatchEvent(new CustomEvent('soundkeep-clip', { detail: { key, value } }))
    }
  rev = result.rev
  state.lastSync = Date.now()
  state.syncError = ''
  if (pending.size) window.setTimeout(check, 500)
  notify()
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
  if (busy || !started) return
  state.checking = busy = true
  notify()
  try {
    const release: Release = await (await request('health', undefined, 4000)).json()
    if (!release.id) throw Error('Server unavailable')
    state.update = release.id !== build ? release : null
    state.connected = true
    state.checked = true
    notify()
    setupWorker()
    const jobs: Promise<void>[] = [sync()]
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
    notify()
    if (state.connected && !state.syncError && pending.size) {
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
  notify()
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
  for (const key of ['prefs', 'downloads', 'library', 'waiting', 'lastSync', 'refresh'] as const) {
    const stored = await d.get('meta', key)
    if (stored !== undefined)
      Object.assign(state, { [key]: key === 'prefs' ? { ...state.prefs, ...stored } : stored })
  }
  rev = (await d.get('meta', 'rev')) || 0
  const tx = d.transaction('records')
  const [keys, values] = await Promise.all([tx.store.getAllKeys(), tx.store.getAll()])
  keys.forEach((k, i) => records.set(String(k), values[i]))
  for (const c of await d.getAll('pending')) pending.set(c.key, c)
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
      toast('Pair Podcast Index again in Settings')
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
