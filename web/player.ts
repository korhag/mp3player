import { useSyncExternalStore } from 'react'
import { edit, notify, progress, save, state, toast, uid, version, type Download, type Entry } from './data'
import { read, remove } from './downloads'
import { recordEvent } from './playbackEvents'
export const audio = document.createElement('audio') as HTMLAudioElement & { keepAlive?: AudioContext }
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
// Only comparison builds delegate Play and Pause to the browser.
const systemControls = import.meta.env.VITE_TEST_NATIVE_CONTROLS === '1'
const session = (navigator as Navigator & {
  audioSession?: { type: string }
}).audioSession
// Comparison builds leave Play and Pause to the browser and skip the keep-alive.
const keepAliveEnabled = !systemControls
const KEEP_ALIVE_PAUSE_MS = 2 * 60 * 60 * 1000
// Quiet enough to miss, but not digital silence. WebKit treats a silent output
// as not playing, which would let iOS suspend the app after a pause.
const KEEP_ALIVE_LEVEL = 0.0001
let keepAlive: AudioContext | undefined
let keepAliveTone: ConstantSourceNode | undefined
let keepAliveWanted = false
let keepAliveStopping = false
let keepAliveTimer = 0
let keepAliveStarting = false
type ResumeCheck = {
  from: number
  retried: boolean
  sample?: number
  seen?: number
  waiting?: boolean
  bufferedEnd?: number
  timer?: number
}
let resumeCheck: ResumeCheck | undefined
let playAttempt = 0
let baseTime = 0
const ticks = new EventTarget()
const subscribe = (fn: () => void) => {
  ticks.addEventListener('tick', fn)
  return () => ticks.removeEventListener('tick', fn)
}
export const usePlayhead = () => useSyncExternalStore(subscribe, () => player.time)
function log(kind: string, detail?: string) {
  const parts = [detail, liveTime().toFixed(2) + 's', document.visibilityState, keepAlive?.state]
  recordEvent(kind, parts.filter(Boolean).join(' · '))
}
function keepAliveRunning() {
  return keepAlive?.state === 'running'
}
function watchKeepAlive(ctx: AudioContext) {
  ctx.onstatechange = () => {
    if (keepAlive !== ctx || keepAliveStopping || !keepAliveWanted || keepAliveStarting) return
    if (ctx.state === 'running') return
    keepAliveWanted = false
    clearTimeout(keepAliveTimer)
    keepAliveTimer = 0
    log('keepalive-lost')
  }
}
function discardKeepAlive() {
  const ctx = keepAlive
  const tone = keepAliveTone
  keepAlive = undefined
  keepAliveTone = undefined
  audio.keepAlive = undefined
  if (!ctx) return
  ctx.onstatechange = null
  try {
    tone?.stop()
  } catch {
    // The tone may already have stopped with the context.
  }
  if (ctx.state !== 'closed') void ctx.close().catch(() => {})
}
function createKeepAlive() {
  const Ctor =
    window.AudioContext ||
    (window as Window & { webkitAudioContext?: typeof AudioContext }).webkitAudioContext
  if (!Ctor) return
  const ctx = new Ctor()
  const tone = new ConstantSourceNode(ctx, { offset: KEEP_ALIVE_LEVEL })
  tone.connect(ctx.destination)
  tone.start()
  keepAlive = ctx
  keepAliveTone = tone
  audio.keepAlive = ctx
  watchKeepAlive(ctx)
}
function startKeepAlive() {
  if (!keepAliveEnabled) return
  if (session)
    try {
      // Web Audio may keep running in the background only for this category.
      if (session.type !== 'playback') session.type = 'playback'
    } catch {
      /* iOS selects its default audio session. */
    }
  const started = keepAliveWanted && keepAliveRunning()
  keepAliveWanted = true
  keepAliveStopping = false
  clearTimeout(keepAliveTimer)
  keepAliveTimer = 0
  // An interrupted context often cannot be resumed. The next Play replaces it.
  // WebKit uses "interrupted", which the standard AudioContext state type omits.
  if (keepAlive && ((keepAlive.state as string) === 'interrupted' || keepAlive.state === 'closed'))
    discardKeepAlive()
  if (!keepAlive) createKeepAlive()
  if (!keepAlive) {
    keepAliveWanted = false
    log('keepalive-lost')
    return
  }
  if (keepAlive.state === 'running') {
    if (!started) log('keepalive-start')
    return
  }
  keepAliveStarting = true
  log('keepalive-start')
  const ctx = keepAlive
  void ctx.resume().then(
    () => {
      if (keepAlive === ctx) keepAliveStarting = false
    },
    () => {
      if (keepAlive === ctx) keepAliveStarting = false
      if (!keepAliveWanted || keepAlive !== ctx) return
      keepAliveWanted = false
      log('keepalive-lost')
    },
  )
}
function stopKeepAlive() {
  clearTimeout(keepAliveTimer)
  keepAliveTimer = 0
  if (!keepAliveWanted && !keepAliveRunning()) return
  keepAliveWanted = false
  keepAliveStopping = true
  keepAliveStarting = false
  if (keepAlive && keepAlive.state === 'running') void keepAlive.suspend().catch(() => {})
  keepAliveStopping = false
  log('keepalive-stop')
}
function syncKeepAlive() {
  if (!keepAliveEnabled) return
  if (wanted) {
    clearTimeout(keepAliveTimer)
    keepAliveTimer = 0
    return
  }
  if (document.hidden && keepAliveWanted && keepAliveRunning()) {
    keepAliveTimer ||= window.setTimeout(() => stopKeepAlive(), KEEP_ALIVE_PAUSE_MS)
    return
  }
  stopKeepAlive()
}
function liveTime() {
  if (pending !== null) return pending
  if (loaded && !starting) return Math.max(0, audio.currentTime - baseTime)
  return player.time
}
export function checkpoint() {
  persist(true)
}
// A pagehide handler can finish while its IndexedDB transaction is still
// pending. Pair a small synchronous checkpoint with this specific queue item.
const positionKey = 'soundkeep-position'
function rememberPosition(seconds: number) {
  const p = state.prefs
  p.position = seconds
  if (!p.playbackId) return
  try {
    localStorage.setItem(positionKey, JSON.stringify({ id: p.playbackId, seconds }))
  } catch {
    // Normal saves still work when localStorage is unavailable.
  }
}
function recoverPosition() {
  const p = state.prefs
  if (!p.playbackId || !current()) return
  try {
    const saved = JSON.parse(localStorage.getItem(positionKey) || 'null')
    if (saved?.id === p.playbackId && Number.isFinite(saved.seconds) && saved.seconds >= 0)
      p.position = saved.seconds
  } catch {
    // Keep the position from IndexedDB.
  }
}
function persist(force = false) {
  const e = current()
  if (!e || !loaded || starting || finished || player.seeking || (!force && Date.now() - lastSave < 10000))
    return
  lastSave = Date.now()
  // A visibility change, seeked event or update can force a save mid-recovery.
  const position = resumeCheck ? Math.max(0, resumeCheck.from - baseTime) : liveTime()
  rememberPosition(position)
  save('prefs', false)
  if (e.episode && !e.clip) {
    const played = player.duration > 0 && player.duration - position <= 30
    edit({ ['progress:' + e.url]: { played, seconds: played ? 0 : position } })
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
  cancelResumeCheck()
  const next = Math.max(0, Math.min(player.duration || Infinity, seconds))
  pending = next
  player.time = next
  player.seeking = true
  player.failed = false
  rememberPosition(next)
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
  checkResume()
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
  if (!audio.paused && !resumeCheck) persist()
  ticks.dispatchEvent(new Event('tick'))
}
function cancelResumeCheck() {
  clearTimeout(resumeCheck?.timer)
  resumeCheck = undefined
}
// Now Playing can extrapolate a moving clock. Require two advancing samples of
// the media element itself. One early timeupdate can be followed by a stall.
function checkResume(timeout = false) {
  const check = resumeCheck
  if (!check) return
  if (!wanted || audio.paused || audio.ended || audio.error) return cancelResumeCheck()
  if (player.seeking || audio.seeking) {
    clearTimeout(check.timer)
    check.timer = undefined
    check.sample = undefined
    return
  }
  // A background handoff can stop at "waiting" without ever sending canplay.
  // Give the stream time to load, but don't leave Play blocked indefinitely.
  const waiting = starting || audio.readyState < audio.HAVE_FUTURE_DATA
  if (check.waiting !== waiting) {
    clearTimeout(check.timer)
    check.timer = undefined
    check.waiting = waiting
    check.bufferedEnd = undefined
    timeout = false
  }
  const time = audio.currentTime
  if (waiting) check.sample = undefined
  else if (time > check.from + 0.05) {
    if (check.sample === undefined) {
      check.sample = time
      // Background pages sometimes get their first sample only at the timeout.
      if (timeout) {
        check.timer = undefined
        timeout = false
      }
    } else if (time >= check.sample + 0.5) {
      log('resumed')
      // Some restores advance after the initial seek without another playing
      // event. Keep the button and the system controls in sync in that case.
      if (!player.playing || player.loading || player.buffering) {
        player.loading = player.buffering = player.interrupted = player.failed = false
        changed()
        prepareNext()
      }
      return cancelResumeCheck()
    }
  }
  if (!timeout) {
    check.timer ??= window.setTimeout(() => checkResume(true), waiting ? 8000 : 1500)
    return
  }
  // A slow start can still be moving when the timer fires. Retry only once the
  // position has stopped since the last look, otherwise the seek jumps backward.
  const seen = check.seen ?? check.from
  check.seen = time
  if (!waiting && time > seen + 0.05) {
    check.sample = time
    check.timer = window.setTimeout(() => checkResume(true), 1500)
    return
  }
  check.timer = undefined
  log(check.retried ? 'resume-stalled' : 'resume-retry', waiting ? 'waiting' : 'seek')
  // Keep the original pause point if the clock moved without audible output.
  audio.pause()
  try {
    if (!starting) audio.currentTime = check.from
  } catch {
    log('resume-seek-failed')
    return cancelResumeCheck()
  }
  check.sample = undefined
  if (check.retried) {
    cancelResumeCheck()
    playAttempt++
    player.loading = player.buffering = false
    player.interrupted = true
    changed()
    return
  }
  check.retried = true
  play()
}
async function play() {
  const attempt = ++playAttempt
  try {
    if (session)
      try {
        // Keep the playback category stable across pauses and queue changes.
        if (session.type !== 'playback') session.type = 'playback'
      } catch {
        /* iOS selects its default audio session. */
      }
    wanted = true
    userPaused = false
    player.interrupted = false
    player.failed = false
    startKeepAlive()
    const started = audio.play()
    checkResume()
    await started
    if (attempt === playAttempt && wanted) log('play')
  } catch (err) {
    if (attempt !== playAttempt || !wanted) return
    // A system Pause may reject play() before the element's pause event arrives.
    if (err instanceof DOMException && err.name === 'AbortError') return
    log('play-error', err instanceof DOMException ? err.name : 'Error')
    cancelResumeCheck()
    player.loading = false
    player.failed = true
    stopKeepAlive()
    changed()
    toast('Tap play to resume or check the audio source.')
  }
}
function reset(continuing = false) {
  persist(true)
  state.prefs.playbackId = ''
  cancelResumeCheck()
  if (!continuing) stopKeepAlive()
  playAttempt++
  ticket++
  loaded = false
  finished = false
  starting = false
  pending = null
  clearTimeout(seekTimer)
  if (!continuing) {
    audio.pause()
    audio.removeAttribute('src')
  }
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
async function open(position?: number, continuing = false) {
  const e = current()
  if (!e) return
  // Start inside the tap, before a download read can leave the user gesture.
  startKeepAlive()
  const id = ++ticket
  player.duration = e.duration
  player.time = position ?? pending ?? (e.episode && !e.clip ? progress(e.url).seconds : 0)
  pending = player.time
  state.prefs.playbackId = uid()
  state.prefs.position = player.time
  save('prefs', false)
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
    stopKeepAlive()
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
    stopKeepAlive()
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
    // The element normally applies the initial offset when metadata arrives.
    // Repeating that seek can interrupt the pending play() on WebKit.
    const target = baseTime + (pending ?? player.time)
    if (Math.abs(audio.currentTime - target) > 0.1) applySeek()
    else if (audio.paused && audio.seeking) player.seeking = true
    else {
      pending = null
      player.seeking = false
    }
    status()
  }
  audio.src = object || e.url
  if (offset) audio.currentTime = offset
  if (continuing || offset) resumeCheck = { from: offset, retried: false }
  log(continuing ? 'queue-next' : 'start', object ? 'local' : 'stream')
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
  } else {
    // A second command can arrive before the next timeupdate.
    checkResume()
    if (resumeCheck) {
      // Preserve the retry limit but pass a fresh user gesture through to
      // a pending play() when iOS hasn't started the next item yet.
      if (resumeCheck.waiting) play()
      return
    }
    if (!starting && !player.seeking) resumeCheck = { from: audio.currentTime, retried: false }
    play()
  }
}
function pause() {
  playAttempt++
  if (!loaded) ticket++ // A local file may still be opening.
  cancelResumeCheck()
  userPaused = true
  wanted = false
  player.interrupted = player.loading = player.buffering = false
  audio.pause()
  // iOS can suspend the page before it delivers the queued pause event.
  player.time = liveTime()
  persist(true)
  syncKeepAlive()
  changed()
}
export function toggle() {
  if (!current()) return
  if (!loaded || audio.error || finished || audio.paused) {
    log('user-play')
    retryPlayback()
  } else {
    pause()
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
    // The ended element is already paused. Replace the source directly to
    // avoid reporting an empty player between consecutive episodes.
    reset(automatic)
    p.index = i
    p.position = 0
    save('prefs')
    open(restart ? 0 : undefined, automatic)
  } else if (automatic) {
    log('queue-end')
    stopKeepAlive()
    changed()
    rememberPosition(0)
    p.playbackId = ''
    save('prefs')
  } else if (direction < 0) seek(0)
}
function finish() {
  if (finished || !loaded) return
  log('ended')
  cancelResumeCheck()
  finished = true
  wanted = false
  const e = current()
  if (e?.episode && !e.clip) edit({ ['progress:' + e.url]: { played: true, seconds: 0 } })
  step(1, true)
}
function reconcile() {
  player.playing = !audio.paused
  player.loading = loaded && !audio.paused && (starting || audio.readyState < 2)
  if (wanted && audio.paused && !userPaused && !finished) {
    player.interrupted = true
    log('interrupted')
  }
  if (!audio.paused) {
    player.interrupted = false
    status()
  }
  changed()
}
export function restore() {
  recoverPosition()
  player.time = state.prefs.position
  player.duration = current()?.duration || 0
  log('launch', 'v' + version + (systemControls ? ' · System controls' : ' · Soundkeep controls'))
  document.body.append(audio)
  audio.addEventListener('timeupdate', status)
  audio.addEventListener('play', () => {
    if (audio.paused || !loaded) return
    // WebKit can operate the element directly without calling our handlers.
    if (userPaused || !wanted || player.interrupted) {
      if (!starting && !player.seeking)
        resumeCheck = { from: baseTime + state.prefs.position, retried: false }
      userPaused = false
      wanted = true
      startKeepAlive()
      checkResume()
    }
    log('media-play')
  })
  audio.addEventListener('pause', () => {
    // A rapid resume or an internal retry can overtake the queued pause event.
    // Leave a natural end to finish(), which knows whether a next item exists.
    if (!audio.paused || audio.ended || !loaded || finished) return
    cancelResumeCheck()
    status()
    if (!userPaused) persist(true)
    if (systemControls && !player.interrupted) {
      userPaused = true
      wanted = false
    }
    if (wanted && !userPaused) player.interrupted = true
    player.loading = player.buffering = false
    if (!wanted) syncKeepAlive()
    log('pause')
    changed()
  })
  audio.addEventListener('playing', () => {
    if (audio.paused) return
    player.loading = player.buffering = player.interrupted = player.failed = false
    checkResume()
    changed()
    prepareNext()
    log('playing')
  })
  audio.addEventListener('waiting', () => {
    if (audio.paused || !loaded) return
    player.loading = true
    player.buffering = true
    checkResume()
    notify()
    log('waiting', 'readyState ' + audio.readyState)
  })
  audio.addEventListener('stalled', () => {
    if (loaded && !audio.paused) log('stalled', 'readyState ' + audio.readyState)
  })
  audio.addEventListener('progress', () => {
    // WebKit can repeatedly fire progress with an empty or unchanged buffer.
    // Give a slow stream more time only if it actually gained playable data.
    if (!resumeCheck?.waiting) return
    const ranges = audio.buffered
    if (!ranges.length) return
    const end = ranges.end(ranges.length - 1)
    if (end <= (resumeCheck.bufferedEnd ?? 0)) return
    resumeCheck.bufferedEnd = end
    clearTimeout(resumeCheck.timer)
    resumeCheck.timer = undefined
    checkResume()
  })
  audio.addEventListener('canplay', () => {
    player.buffering = false
    if (!starting) player.loading = false
    checkResume()
    notify()
  })
  audio.addEventListener('seeked', () => {
    if (!loaded || starting || audio.seeking) return
    // WebKit can report the requested offset at loadedmetadata but finish the
    // seek at zero. Correct it once, paused.
    if (audio.paused && pending !== null && audio.currentTime < 0.1 && baseTime + pending > 0.1) {
      applySeek()
      pending = null
      return
    }
    player.seeking = false
    pending = null
    status()
    persist(true)
    notify()
    log('seeked')
  })
  audio.addEventListener('ended', finish)
  audio.addEventListener('error', () => {
    if (loaded) {
      cancelResumeCheck()
      player.loading = player.buffering = false
      player.failed = true
      stopKeepAlive()
      changed()
      log('error', 'media ' + (audio.error?.code ?? 'unknown'))
      toast('Audio unavailable. Try downloading it first.')
    }
  })
  const hide = (event: Event) => {
    persist(true)
    log(event.type === 'pagehide' ? 'pagehide' : 'hidden')
  }
  const show = (event: Event) => {
    log(event.type === 'pageshow' ? 'pageshow' : 'visible')
    if (!wanted) stopKeepAlive()
    reconcile()
  }
  document.addEventListener('visibilitychange', (event) => {
    if (document.hidden) hide(event)
    else show(event)
  })
  window.addEventListener('pagehide', hide)
  window.addEventListener('pageshow', show)
  if (media) {
    const actions: Partial<Record<MediaSessionAction, MediaSessionActionHandler>> = {
      previoustrack: () => step(-1),
      nexttrack: () => step(1),
      seekforward: (a) => skip(a.seekOffset || state.prefs.forward),
      seekbackward: (a) => skip(-(a.seekOffset || state.prefs.back)),
      seekto: (a) => seek(a.seekTime || 0),
    }
    if (!systemControls) {
      actions.play = () => {
        log('remote-play')
        retryPlayback()
      }
      actions.pause = () => {
        log('remote-pause')
        pause()
      }
    }
    for (const [action, handler] of Object.entries(actions))
      try {
        media.setActionHandler(action as MediaSessionAction, handler)
      } catch {
        log('unsupported-control', action)
      }
  }
}
