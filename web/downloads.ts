import {
  check,
  db,
  notify,
  onServer,
  request,
  save,
  state,
  toast,
  uid,
  type Download,
  type Entry,
  type Track,
} from './data'
import { remote } from './podcasts'

export const transfers = new Map<string, { fraction: number; controller: AbortController }>()
const failed = new Set<string>()
const root = async () => navigator.storage?.getDirectory?.().catch(() => null)
const parts = (file: string) => IDBKeyRange.bound([file, 0], [file, Number.MAX_SAFE_INTEGER])
export async function read(d: Download): Promise<Blob> {
  const file = d.file.startsWith('parts-')
    ? new Blob(await (await db).getAll('audio', parts(d.file)))
    : d.file.startsWith('db-')
      ? await (await db).get('audio', d.file)
      : await (await (await root())!.getFileHandle(d.file)).getFile()
  if (!file || file.size !== d.size) throw Error('Missing download')
  return file.slice(0, file.size, d.type)
}
async function erase(file: string) {
  if (file.startsWith('parts-')) await (await db).delete('audio', parts(file))
  else if (file.startsWith('db-')) await (await db).delete('audio', file)
  else await (await root())?.removeEntry(file).catch(() => {})
}
// Reclaim interrupted downloads on launch. A transfer open in another window
// holds its lock until the catalog entry and marker have been committed together.
export async function cleanInterrupted() {
  if (!navigator.locks) return
  const d = await db
  for (const key of await d.getAllKeys('meta', IDBKeyRange.bound('partial:', 'partial:\uffff'))) {
    await navigator.locks.request(String(key), { ifAvailable: true }, async (lock) => {
      if (!lock) return
      const name = await d.get('meta', key)
      if (!name) return
      await erase(name)
      await erase('parts-' + name)
      await d.delete('meta', key)
    })
  }
}
export function remove(id: string) {
  cancel(id)
  commits = commits
    .then(async () => {
      const d = state.downloads[id]
      if (!d) return
      const next = { ...state.downloads }
      delete next[id]
      await (await db).put('meta', next, 'downloads')
      state.downloads = next
      notify()
      await erase(d.file)
    })
    .catch(toast)
  return commits
}
type Writer = {
  write: (chunk: Uint8Array<ArrayBuffer>) => Promise<void>
  close: () => Promise<void>
  abort: () => Promise<void>
}
async function diskWriter(name: string): Promise<Writer | undefined> {
  const dir = await root()
  if (!dir) return
  const file = await dir.getFileHandle(name, { create: true })
  if (file.createWritable) return file.createWritable()
  const worker = new Worker(new URL('./writer.js', import.meta.url), { type: 'module' })
  const send = (msg: object) =>
    new Promise<void>((ok, fail) => {
      worker.onmessage = ({ data }) => (data.ok ? ok() : fail(new DOMException(data.error, data.name)))
      worker.onerror = () => fail(Error('Could not open offline storage'))
      worker.postMessage(msg)
    })
  try {
    await send({ name })
  } catch {
    worker.terminate()
    await erase(name)
    return
  }
  return {
    write: (chunk) => send({ chunk }),
    close: async () => {
      await send({ close: true })
      worker.terminate()
    },
    abort: async () => worker.terminate(),
  }
}
// Commit the catalog before disposing an older copy. Serialize simultaneous
// finishes so a failure cannot discard another completed download.
let commits = Promise.resolve()
function commit(
  entry: Entry,
  file: string,
  size: number,
  type: string,
  marker: string,
  extra: Partial<Download> = {},
) {
  const result = commits.then(async () => {
    const old = state.downloads[entry.id]?.file
    const next = { ...state.downloads, [entry.id]: { entry, file, size, type, ...extra } }
    const tx = (await db).transaction('meta', 'readwrite')
    tx.store.put(next, 'downloads')
    tx.store.delete(marker)
    await tx.done
    state.downloads = next
    notify()
    if (old) await erase(old).catch(() => {})
  })
  commits = result.catch(() => {})
  return result
}
export async function storeFile(
  entry: Entry,
  res: Response,
  signal?: AbortSignal,
  extra: Partial<Download> = {},
) {
  const name = uid()
  const marker = 'partial:' + name
  const write = () => writeAudio(name, marker, entry, res, signal, extra)
  return navigator.locks ? navigator.locks.request(marker, write) : write()
}
async function writeAudio(
  name: string,
  marker: string,
  entry: Entry,
  res: Response,
  signal?: AbortSignal,
  extra: Partial<Download> = {},
) {
  let file = name
  if (!res.body) throw Error('No audio returned')
  const reader = res.body.getReader()
  let writable: Writer | undefined
  const d = await db
  try {
    await d.put('meta', name, marker)
    writable = await diskWriter(name)
    if (!writable) file = 'parts-' + name
    let index = 0
    const expected = res.headers.get('content-encoding') ? 0 : Number(res.headers.get('content-length'))
    let size = 0,
      stamp = 0
    const type = res.headers.get('content-type')?.split(';')[0] || 'audio/mpeg'
    if (type.startsWith('text/') || type === 'application/json') throw Error('Invalid audio response')
    while (true) {
      signal?.throwIfAborted()
      const { value, done } = await reader.read()
      if (done) break
      size += value.byteLength
      const bytes = value as Uint8Array<ArrayBuffer>
      if (writable) await writable.write(bytes)
      else {
        // WebKit can reject Blob writes to IndexedDB. Keep bounded binary
        // chunks instead, even if the response arrives in a single buffer.
        const partSize = 1024 * 1024
        for (let i = 0; i < bytes.length; i += partSize) {
          await d.put('audio', bytes.slice(i, i + partSize), [file, index++])
        }
      }
      const current = transfers.get(entry.id)
      if (current && Date.now() - stamp > 300) {
        stamp = Date.now()
        current.fraction = expected ? size / expected : 0
        notify()
      }
    }
    signal?.throwIfAborted()
    if (!size || (expected && expected !== size)) throw Error('Incomplete download')
    if (writable) await writable.close()
    writable = undefined
    signal?.throwIfAborted()
    await commit(entry, file, size, type, marker, extra)
  } catch (err) {
    await reader.cancel().catch(() => {})
    await writable?.abort().catch(() => {})
    await erase(file)
    await d.delete('meta', marker)
    throw err
  }
}
export function cancel(id: string) {
  state.waiting = state.waiting.filter((e) => e.id !== id)
  transfers.get(id)?.controller.abort()
  failed.delete(id)
  save('waiting')
}
export function download(...entries: Entry[]) {
  for (const e of entries) {
    if (!state.downloads[e.id] && !state.waiting.some((t) => t.id === e.id)) state.waiting.push(e)
    failed.delete(e.id)
  }
  save('waiting')
  pump()
}
export async function fetchAudio(e: Entry, signal?: AbortSignal) {
  const res = e.episode
    ? await remote(e.url, 'audio', undefined, signal)
    : await fetch(e.url, { signal })
  if (!res.ok) throw Error('Cannot reach audio')
  return res
}
export async function renderClip(e: Entry, signal?: AbortSignal) {
  if (!e.clip || !e.episode) throw Error('Missing source')
  const existing = state.downloads[e.id]
  if (existing) return read(existing)
  const parent = state.downloads['episode:' + JSON.stringify([e.episode.feed_url, e.episode.guid])]
  const audio = parent ? await read(parent) : await (await fetchAudio(e, signal)).blob()
  const worker = new Worker(new URL('./encoder.ts', import.meta.url), { type: 'module' })
  try {
    const range = e.clip.range
    signal?.throwIfAborted()
    return await new Promise<Blob>((resolve, reject) => {
      const stop = () => reject(Error('Canceled'))
      signal?.addEventListener('abort', stop, { once: true })
      worker.onmessage = async ({ data }) => {
        if (data.blob) return resolve(data.blob)
        if (data.error) return reject(Error(data.error))
        if (data.decode)
          try {
            const ctx = new OfflineAudioContext(2, 1, 44100)
            const buf = await ctx.decodeAudioData(await audio.arrayBuffer())
            const cut = (channel: number) =>
              buf.getChannelData(channel).slice(range.start_ms * 44.1, range.end_ms * 44.1)
            worker.postMessage({ left: cut(0), right: cut(buf.numberOfChannels - 1) })
          } catch {
            reject(Error('Cannot decode episode'))
          }
      }
      worker.onerror = () => reject(Error('Cannot encode clip'))
      worker.postMessage({ audio, range })
    })
  } finally {
    worker.terminate()
  }
}
export async function exportClip(e: Entry) {
  toast('Preparing MP3…')
  const blob = await renderClip(e)
  const a = document.createElement('a')
  a.href = URL.createObjectURL(blob)
  a.download = e.title + '.mp3'
  a.click()
  setTimeout(() => URL.revokeObjectURL(a.href), 60000)
  toast('MP3 ready')
}
export function pump() {
  if (transfers.size >= 2) return
  const e = state.waiting.find(
    (t) =>
      !failed.has(t.id) &&
      !transfers.has(t.id) &&
      (t.episode ? navigator.onLine || !!t.clip : state.connected),
  )
  if (!e) return
  const controller = new AbortController()
  transfers.set(e.id, { fraction: 0, controller })
  notify()
  const signal = controller.signal
  const response = e.clip
    ? renderClip(e, signal).then((blob) => new Response(blob))
    : fetchAudio(e, signal)
  response
    .then((res) => storeFile(e, res, signal))
    .then(() => {
      state.waiting = state.waiting.filter((t) => t.id !== e.id)
      save('waiting')
      toast('Available offline · ' + e.title)
    })
    .catch((err) => {
      if (signal.aborted) return
      failed.add(e.id)
      toast(
        err.name === 'QuotaExceededError'
          ? 'Storage full. Remove a download and retry.'
          : 'Download queued · ' + err.message,
      )
    })
    .finally(() => {
      transfers.delete(e.id)
      notify()
      pump()
    })
  pump()
}
const audioExt = /\.(mp3|m4a|aac|wav|flac|ogg|opus|caf|aif|aiff|mp4)$/i
async function sha256(file: Blob) {
  const digest = await crypto.subtle.digest('SHA-256', await file.arrayBuffer())
  return [...new Uint8Array(digest)].map((b) => b.toString(16).padStart(2, '0')).join('')
}
async function tags(file: File) {
  const empty = { title: '', artist: '', album: '', seconds: 0 }
  const worker = new Worker(new URL('./tags.ts', import.meta.url), { type: 'module' })
  try {
    return await new Promise<typeof empty>((resolve) => {
      worker.onmessage = ({ data }) => resolve(data)
      worker.onerror = () => resolve(empty)
      worker.postMessage(file)
    })
  } finally {
    worker.terminate()
  }
}
function playable(file: File) {
  const probe = document.createElement('audio')
  if (file.type && probe.canPlayType(file.type)) return true
  return audioExt.test(file.name)
}
export type ImportResult = {
  imported: string[]
  skipped: string[]
  failed: { name: string; error: string }[]
}
export async function importMusic(
  files: File[],
  folder: string,
  signal?: AbortSignal,
  onProgress?: (done: number, total: number, name: string) => void,
): Promise<ImportResult> {
  const result: ImportResult = { imported: [], skipped: [], failed: [] }
  const dest = folder.trim() || 'On this iPhone'
  for (const [index, file] of files.entries()) {
    signal?.throwIfAborted()
    onProgress?.(index, files.length, file.name)
    try {
      if (!file.size) throw Error('Empty file')
      if (!playable(file)) throw Error('Unsupported audio')
      const hash = await sha256(file)
      if (state.downloads[hash]?.imported) {
        result.skipped.push(file.name)
        continue
      }
      const meta = await tags(file)
      const title = meta.title || file.name.replace(/\.[^.]+$/, '')
      const track: Track = {
        hash,
        path: dest + '/' + file.name,
        title,
        artist: meta.artist,
        album: meta.album,
        seconds: meta.seconds,
      }
      const entry: Entry = {
        id: hash,
        title,
        artist: meta.artist || meta.album || 'Music',
        url: '',
        duration: meta.seconds,
      }
      await storeFile(entry, new Response(file), signal, {
        imported: true,
        verified: true,
        filename: file.name,
        folder: dest,
        track,
      })
      result.imported.push(file.name)
    } catch (err) {
      if ((err as Error).name === 'AbortError') throw err
      result.failed.push({
        name: file.name,
        error:
          (err as Error).name === 'QuotaExceededError'
            ? 'Storage full'
            : (err as Error).message || 'Could not import',
      })
    }
  }
  onProgress?.(files.length, files.length, '')
  if (!state.prefs.folders.includes(dest)) {
    state.prefs.folders = [...state.prefs.folders, dest]
    save('prefs')
  }
  return result
}
export function moveImported(ids: string[], folder: string) {
  const dest = folder.trim() || 'On this iPhone'
  const next = { ...state.downloads }
  for (const id of ids) {
    const row = next[id]
    if (!row?.imported) continue
    next[id] = {
      ...row,
      folder: dest,
      track: row.track ? { ...row.track, path: dest + '/' + (row.filename || row.entry.title) } : row.track,
    }
  }
  state.downloads = next
  save('downloads')
  if (!state.prefs.folders.includes(dest)) {
    state.prefs.folders = [...state.prefs.folders, dest]
    save('prefs')
  }
}
export type UploadResult = { uploaded: string[]; skipped: string[]; failed: { name: string; error: string }[] }
export async function uploadImported(ids: string[], signal?: AbortSignal): Promise<UploadResult> {
  const result: UploadResult = { uploaded: [], skipped: [], failed: [] }
  if (!state.connected) throw Error('Connect to Soundkeep to upload.')
  for (const id of ids) {
    signal?.throwIfAborted()
    const row = state.downloads[id]
    if (!row?.imported) continue
    const name = row.filename || row.entry.title
    try {
      if (onServer(id)) {
        result.skipped.push(name)
        continue
      }
      const blob = await read(row)
      const path = 'iPhone/' + (row.folder && row.folder !== 'On this iPhone' ? row.folder + '/' : '') + name
      const params = { hash: id, path, total: blob.size, keep: true }
      let offset = (await (await request('uploads', params)).json()).offset as number
      if (offset >= blob.size) {
        result.skipped.push(name)
        continue
      }
      while (offset < blob.size) {
        signal?.throwIfAborted()
        const chunk = blob.slice(offset, offset + 2 * 1024 * 1024)
        const res = await fetch(
          '/api/v1/uploads?' +
            new URLSearchParams({
              hash: id,
              path,
              total: String(blob.size),
              offset: String(offset),
              keep: '1',
            }),
          { method: 'PUT', headers: { 'X-Soundkeep': '1' }, body: chunk, signal },
        )
        if (!res.ok) throw Error((await res.json().catch(() => null))?.error || 'Upload failed')
        const next = (await res.json()).offset as number
        if (next <= offset) throw Error('Upload stalled')
        offset = next
      }
      result.uploaded.push(name)
    } catch (err) {
      if ((err as Error).name === 'AbortError') throw err
      result.failed.push({ name, error: (err as Error).message || 'Upload failed' })
    }
  }
  if (result.uploaded.length) await check()
  return result
}
export function retry() {
  failed.clear()
  pump()
}
window.addEventListener('online', retry)
window.addEventListener('soundkeep-online', retry)
document.addEventListener('visibilitychange', () => {
  if (!document.hidden) retry()
})

const artworkRequests = new Map<string, Promise<Blob>>()
async function loadArtwork(url: string) {
  const cache = await caches.open('sk-art')
  const key = '/art/' + encodeURIComponent(url)
  let file = await cache.match(key)
  if (!file) {
    file = url.startsWith('/') ? await fetch(url) : await remote(url, 'image')
    if (!file.ok || !file.headers.get('Content-Type')?.startsWith('image/')) throw Error()
    await cache.put(key, file.clone())
  }
  return file.blob()
}
export async function artwork(url: string) {
  if (!url || !('caches' in window)) return url
  // Many episodes share a cover. Share the bytes while loading, and let
  // each image release its own object URL when the row unmounts.
  let pending = artworkRequests.get(url)
  if (!pending) {
    pending = loadArtwork(url).finally(() => artworkRequests.delete(url))
    artworkRequests.set(url, pending)
  }
  return URL.createObjectURL(await pending)
}

window.addEventListener('soundkeep-clip', (event) => {
  const { key, value } = (event as CustomEvent).detail
  const old = state.downloads[key]?.entry.clip || state.waiting.find((e) => e.id === key)?.clip
  if (
    old &&
    (!value || value.range.start_ms !== old.range.start_ms || value.range.end_ms !== old.range.end_ms ||
      value.episode.feed_url !== old.episode.feed_url || value.episode.guid !== old.episode.guid)
  ) {
    cancel(key)
    // A rendered clip is also a local audio file. Keep it in Downloads
    // under a separate key so a changed range cannot play the old bytes.
    commits = commits.then(async () => {
      const d = state.downloads[key]
      if (!d) return
      const id = 'archive:' + uid()
      const entry = { ...d.entry, id, title: d.entry.title + ' (previous clip)',
        clip: undefined, episode: undefined, url: '' }
      const next = { ...state.downloads, [id]: { ...d, entry } }
      delete next[key]
      await (await db).put('meta', next, 'downloads')
      state.downloads = next
      notify()
    }).catch(toast)
  }
})
