import { useSyncExternalStore } from 'react'
import { edit, notify, progress, save, state, toast, type Download, type Entry } from './data'
import { read, remove } from './downloads'

export const audio = document.createElement('audio')
audio.preload = 'auto'
export const player = {
  time: 0,
  duration: 0,
  playing: false,
  loading: false,
  seeking: false,
  buffering: false,
  interrupted: false,
  failed: false,
  mark: null as number | null,
}
export function current() {
  return state.prefs.queue[state.prefs.index]
}
export function statusText() {
  if (player.failed) return 'Playback failed'
  if (player.seeking) return 'Seeking…'
  if (player.buffering) return 'Buffering…'
  if (player.loading) return 'Loading…'
  if (player.interrupted) return 'Paused'
  return ''
}
let ticket = 0,
  object = '',
  lastSave = 0,
  loaded = false,
  starting = false,
  finished = false,
  userPaused = false,
  wanted = false,
  pending: number | null = null,
  seekTimer = 0
const media = navigator.mediaSession
let baseTime = 0
const history: { t: number; kind: string; detail?: string }[] = []
const ticks = new EventTarget()
const subscribe = (fn: () => void) => {
  ticks.addEventListener('tick', fn)
  return () => ticks.removeEventListener('tick', fn)
}
export const usePlayhead = () => useSyncExternalStore(subscribe, () => player.time)
export function playbackLog() {
  return history.slice()
}
function log(kind: string, detail?: string) {
  history.push({ t: Date.now(), kind, detail })
  if (history.length > 40) history.shift()
  try {
    sessionStorage.setItem('soundkeep-playback', JSON.stringify(history))
  } catch {}
}
function liveTime() {
  if (pending !== null) return pending
  if (loaded && !starting) return Math.max(0, audio.currentTime - baseTime)
  return player.time
}
export function checkpoint() {
  persist(true)
}
function persist(force = false) {
  const e = current()
  if (!e || !loaded || starting || finished || player.seeking || (!force && Date.now() - lastSave < 10000))
    return
  lastSave = Date.now()
  state.prefs.position = player.time
  save('prefs', false)
  if (e.episode && !e.clip) {
    const played = player.duration > 0 && player.duration - player.time <= 30
    edit({ ['progress:' + e.url]: { played, seconds: played ? 0 : player.time } })
  }
}
function applySeek() {
  if (pending === null || !loaded || starting) return
  const target = pending
  player.seeking = true
  player.time = target
  try {
    audio.currentTime = baseTime + target
  } catch {
    player.seeking = false
    player.failed = true
    notify()
  }
}
export function seek(seconds: number) {
  const e = current()
  if (!e) return
  const next = Math.max(0, Math.min(player.duration || Infinity, seconds))
  pending = next
  player.time = next
  player.seeking = true
  player.failed = false
  state.prefs.position = next
  notify()
  ticks.dispatchEvent(new Event('tick'))
  clearTimeout(seekTimer)
  seekTimer = window.setTimeout(() => {
    if (!loaded) {
      save('prefs', false)
      return
    }
    applySeek()
  }, 80)
}
export function skip(seconds: number) {
  seek(liveTime() + seconds)
}
function changed() {
  player.playing = !audio.paused
  if (media) media.playbackState = player.playing ? 'playing' : 'paused'
  notify()
}
function status() {
  const e = current()
  if (!e || !loaded || starting || finished || player.seeking) return
  player.time = Math.max(0, audio.currentTime - baseTime)
  player.duration = e.clip ? e.duration : Number.isFinite(audio.duration) ? audio.duration : e.duration
  if (e.clip && player.time >= player.duration) {
    audio.pause()
    finish()
    return
  }
  if (player.duration > 0 && player.time <= player.duration)
    try {
      media?.setPositionState({ duration: player.duration, position: player.time, playbackRate: 1 })
    } catch {}
  if (!audio.paused) persist()
  ticks.dispatchEvent(new Event('tick'))
}
async function play() {
  try {
    const session = (navigator as Navigator & { audioSession?: { type: string } }).audioSession
    if (session)
      try {
        session.type = 'playback'
      } catch {
        /* iOS selects its default audio session. */
      }
    wanted = true
    userPaused = false
    player.interrupted = false
    player.failed = false
    await audio.play()
    log('play')
  } catch (err) {
    if ((err as Error).name !== 'AbortError') {
      player.loading = false
      player.failed = true
      notify()
      log('play-error', (err as Error).name)
      toast('Tap play to resume or check the audio source.')
    }
  }
}
function reset() {
  persist(true)
  ticket++
  loaded = false
  finished = false
  starting = false
  pending = null
  clearTimeout(seekTimer)
  audio.pause()
  audio.removeAttribute('src')
  if (object) {
    URL.revokeObjectURL(object)
    object = ''
  }
  player.time = player.duration = baseTime = 0
  player.mark = null
  player.loading = player.playing = player.seeking = player.buffering = false
  player.interrupted = player.failed = false
}
let prepared: { file: string; blob: Blob } | undefined
function prepareNext() {
  const p = state.prefs
  prepared = undefined
  const cursor = p.order.indexOf(p.index)
  const next = p.queue[p.order[cursor + 1] ?? (p.repeat === 1 ? p.order[0] : -1)]
  const local = next && state.downloads[next.id],
    id = ticket
  if (local)
    read(local)
      .then((blob) => {
        if (ticket === id) prepared = { file: local.file, blob }
      })
      .catch(() => {})
}
function localCopy(e: Entry) {
  return (
    state.downloads[e.id] ||
    (e.clip && e.episode
      ? state.downloads['episode:' + JSON.stringify([e.episode.feed_url, e.episode.guid])]
      : null)
  )
}
async function open(position?: number) {
  const e = current()
  if (!e) return
  const id = ++ticket
  player.duration = e.duration
  player.time = position ?? pending ?? (e.episode && !e.clip ? progress(e.url).seconds : 0)
  pending = player.time
  state.prefs.position = player.time
  player.loading = true
  player.failed = false
  notify()
  const local = localCopy(e)
  if (local)
    try {
      const blob = prepared?.file === local.file ? prepared.blob : await read(local)
      if (id !== ticket) return
      object = URL.createObjectURL(blob)
    } catch {
      if ((local as Download).imported) toast('Could not read this imported file.')
      else {
        await remove(local.entry.id)
        toast('Download missing. Re-download to listen offline.')
      }
    }
  if (id !== ticket) return
  if (!object && ((!e.episode && !state.connected) || !navigator.onLine)) {
    player.loading = false
    player.failed = true
    notify()
    return toast(
      e.episode
        ? 'Download this episode before going offline.'
        : local?.imported
          ? 'This imported file is missing from this device.'
          : 'Connect to Soundkeep to stream this track.',
    )
  }
  if (!object && !/^(https?:\/\/|\/api\/v1\/audio\/)/.test(e.url)) {
    player.loading = false
    player.failed = true
    return toast('Unsupported audio URL')
  }
  baseTime = object && local?.entry.clip ? 0 : (e.clip?.range.start_ms || 0) / 1000
  if (media)
    try {
      media.metadata = new MediaMetadata({
        title: e.title,
        artist: e.artist,
        album: 'Soundkeep',
        artwork: [{ src: e.art || '/icon-512.png' }],
      })
    } catch {}
  loaded = starting = true
  const offset = baseTime + (pending ?? player.time)
  audio.onloadedmetadata = () => {
    if (id !== ticket) return
    starting = false
    const target = pending ?? player.time
    if (target && (!Number.isFinite(audio.duration) || baseTime + target < audio.duration))
      audio.currentTime = baseTime + target
    else if (!target) pending = null
    status()
    if (pending !== null) applySeek()
  }
  audio.src = object || e.url
  if (offset) audio.currentTime = offset
  await play()
}
export function retryPlayback() {
  player.failed = false
  player.interrupted = false
  if (!current()) return
  if (!loaded || audio.error || finished) {
    if (finished) state.prefs.position = 0
    reset()
    open(state.prefs.position)
  } else play()
}
export function toggle() {
  if (!current()) return
  if (!loaded || audio.error || finished) {
    if (finished) state.prefs.position = 0
    reset()
    open(state.prefs.position)
  } else if (audio.paused) play()
  else {
    userPaused = true
    wanted = false
    player.interrupted = false
    audio.pause()
    log('user-pause')
  }
}
export function playQueue(entries: Entry[], idx = 0, position?: number) {
  reset()
  state.prefs.queue = [...entries]
  state.prefs.index = idx
  state.prefs.position = position || 0
  reorder()
  save('prefs')
  open(position)
}
export function enqueue(entries: Entry[], next = false) {
  const p = state.prefs
  p.queue.splice(next ? p.index + 1 : p.queue.length, 0, ...entries)
  if (p.queue.length === entries.length) p.index = 0
  reorder()
  if (next && p.shuffle && p.queue.length > entries.length) {
    const ids = entries.map((_, i) => p.index + 1 + i)
    p.order = [p.index, ...ids, ...p.order.filter((i) => i !== p.index && !ids.includes(i))]
  }
  prepareNext()
  save('prefs')
  toast(next ? 'Playing next' : 'Added to queue')
}
export function removeRow(i: number) {
  const p = state.prefs
  const resume = i === p.index && player.playing
  if (i === p.index) {
    reset()
    p.position = 0
  }
  p.queue.splice(i, 1)
  if (i < p.index || p.index >= p.queue.length) p.index = Math.max(0, p.index - 1)
  reorder()
  save('prefs')
  if (resume) open()
  else if (i === p.index && !loaded) {
    player.duration = current()?.duration || 0
    notify()
  }
}
function reorder() {
  const p = state.prefs
  const order = p.queue.map((_, i) => i)
  if (p.shuffle && order.length) {
    order.splice(p.index, 1)
    for (let i = order.length - 1; i > 0; i--) {
      const j = Math.floor(Math.random() * (i + 1))
      ;[order[i], order[j]] = [order[j], order[i]]
    }
    order.unshift(p.index)
  }
  p.order = order
}
export function toggleShuffle() {
  state.prefs.shuffle = !state.prefs.shuffle
  reorder()
  prepareNext()
  save('prefs')
}
export function step(direction: number, automatic = false) {
  const p = state.prefs
  if (!p.queue.length) return
  if (direction < 0 && liveTime() > 3) {
    seek(0)
    return
  }
  if (p.order.length !== p.queue.length) reorder()
  const order = p.order
  let cursor = order.indexOf(p.index) + direction
  if (automatic && p.repeat === 2) cursor = order.indexOf(p.index)
  else if (p.repeat === 1) cursor = (cursor + order.length) % order.length
  const i = order[cursor]
  if (i !== undefined) {
    const restart = i === p.index
    reset()
    p.index = i
    p.position = 0
    save('prefs')
    open(restart ? 0 : undefined)
  } else if (automatic) {
    p.position = 0
    save('prefs')
  } else if (direction < 0) seek(0)
}
function finish() {
  if (finished || !loaded) return
  finished = true
  wanted = false
  const e = current()
  if (e?.episode && !e.clip) edit({ ['progress:' + e.url]: { played: true, seconds: 0 } })
  step(1, true)
}
function reconcile() {
  player.playing = !audio.paused
  player.loading = starting || audio.readyState < 2
  if (wanted && audio.paused && !userPaused && !finished) {
    player.interrupted = true
    log('interrupted', document.hidden ? 'hidden' : 'visible')
  }
  if (!audio.paused) {
    player.interrupted = false
    status()
  }
  changed()
}
export function restore() {
  player.time = state.prefs.position
  player.duration = current()?.duration || 0
  try {
    const saved = JSON.parse(sessionStorage.getItem('soundkeep-playback') || '[]')
    if (Array.isArray(saved)) history.push(...saved.slice(-40))
  } catch {}
  document.body.append(audio)
  audio.addEventListener('timeupdate', status)
  audio.addEventListener('pause', () => {
    persist(true)
    if (wanted && !userPaused && !finished) {
      player.interrupted = true
      log('pause', document.hidden ? 'hidden' : 'visible')
    } else log('pause')
    changed()
  })
  audio.addEventListener('playing', () => {
    player.loading = player.buffering = player.interrupted = player.failed = false
    changed()
    prepareNext()
    log('playing')
  })
  audio.addEventListener('waiting', () => {
    player.loading = true
    player.buffering = true
    notify()
    log('waiting')
  })
  audio.addEventListener('canplay', () => {
    player.buffering = false
    if (!starting) player.loading = false
    notify()
  })
  audio.addEventListener('seeked', () => {
    player.seeking = false
    pending = null
    status()
    persist(true)
    notify()
    log('seeked', String(player.time))
  })
  audio.addEventListener('ended', finish)
  audio.addEventListener('error', () => {
    if (loaded) {
      player.loading = player.buffering = false
      player.failed = true
      changed()
      log('error')
      toast('Audio unavailable. Try downloading it first.')
    }
  })
  const hide = () => {
    persist(true)
    log('hidden')
  }
  const show = () => {
    log('visible')
    reconcile()
  }
  document.addEventListener('visibilitychange', () => {
    if (document.hidden) hide()
    else show()
  })
  window.addEventListener('pagehide', hide)
  window.addEventListener('pageshow', show)
  if (media) {
    const actions: Partial<Record<MediaSessionAction, MediaSessionActionHandler>> = {
      play: () => audio.paused && toggle(),
      pause: () => {
        userPaused = true
        wanted = false
        audio.pause()
      },
      previoustrack: () => step(-1),
      nexttrack: () => step(1),
      seekforward: (a) => skip(a.seekOffset || state.prefs.forward),
      seekbackward: (a) => skip(-(a.seekOffset || state.prefs.back)),
      seekto: (a) => seek(a.seekTime || 0),
    }
    for (const [action, handler] of Object.entries(actions))
      try {
        media.setActionHandler(action as MediaSessionAction, handler)
      } catch {}
  }
}
