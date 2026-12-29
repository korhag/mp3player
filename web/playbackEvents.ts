import { useSyncExternalStore } from 'react'

// Keep the last few attempts, including the one before iOS relaunched the app.
// Only log player state. Never put media URLs, titles or error messages here.
type PlaybackEvent = { t: number; kind: string; detail: string }
const key = 'soundkeep-playback'
const limit = 60
let events: PlaybackEvent[] = []
try {
  const saved = JSON.parse(localStorage.getItem(key) || '[]')
  if (Array.isArray(saved))
    events = saved.slice(-limit).filter(
      (e) => e && Number.isFinite(e.t) && typeof e.kind === 'string' && typeof e.detail === 'string',
    )
} catch {
  // Playback still works when storage is unavailable.
}

const updates = new EventTarget()
function subscribe(fn: () => void) {
  updates.addEventListener('change', fn)
  return () => updates.removeEventListener('change', fn)
}
export const usePlaybackEvents = () => useSyncExternalStore(subscribe, () => events)

export function recordEvent(kind: string, detail: string) {
  events = [...events.slice(1 - limit), { t: Date.now(), kind, detail }]
  try {
    localStorage.setItem(key, JSON.stringify(events))
  } catch {
    // Keep the in-memory log available.
  }
  updates.dispatchEvent(new Event('change'))
}
