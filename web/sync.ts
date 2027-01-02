// Wire format of the existing revisioned metadata store. Preferences, audio
// and authentication live in separate IndexedDB stores and never enter a batch.
import { portable, validKey } from '../server/portable.mjs'
import type { Clip, EpisodeKey, Note, Show } from './data'

export type Direction = 'sync' | 'import' | 'export'
export type Change = { key: string; value: unknown; base?: unknown; op?: string }
export type Conflict = {
  id: string
  kind: string
  title: string
  local: string
  server: string
  both: boolean
}
export type Choices = Record<string, 'local' | 'server' | 'both'>
export type Summary = {
  added: number
  updated: number
  conflicts: Conflict[]
  removals: { key: string; title: string; target: 'local' | 'server' }[]
}
type Preview = Summary & { token: string; library: string; rev: number; metadata?: boolean }
type Batch = {
  mode: Direction
  since: number
  library?: string
  batch: string
  changes: Change[]
  known: string[]
}
export type Review = {
  request: Batch
  preview: Preview
  ops: Map<string, string | undefined>
  reconnect: boolean
}
export type Commit = Batch & {
  token: string
  decisions: Choices
  confirmRemovals: boolean
}
export type Receipt = {
  batch: string
  library: string
  rev: number
  changes: Change[]
  baseline: Change[]
  accepted: string[]
  added: number
  updated: number
  removed: number
  pending: number
}

const safe = (n: number) => Number.isSafeInteger(n) && n >= 0
const text = (s: unknown): s is string => typeof s === 'string' && !!s
const podcast = (key: string) => !/^(playlist|progress):/.test(key)
function requireValid(ok: unknown): asserts ok {
  if (!ok) throw Error('Invalid sync data. Your local changes are still pending.')
}
export function makeBatch(mode: Direction, since: number, library: string | undefined,
  records: Map<string, unknown>, pending: Map<string, Change>, reconnect: boolean): Batch {
  const include = (key: string) => mode === 'sync' || podcast(key)
  const known = [...records.keys()].filter(include)
  known.forEach(validKey)
  const changes = new Map<string, Change>()
  for (const key of known) {
    if (!reconnect && mode === 'sync' && key !== 'groups' && key !== 'imports') continue
    const value = portable(key, records.get(key))
    changes.set(key, { key, value, base: value })
  }
  for (const { key, value, base } of pending.values()) {
    if (include(key)) changes.set(key, { key, value: portable(key, value),
      base: base === undefined ? undefined : portable(key, base) })
  }
  if (reconnect) for (const change of changes.values()) delete change.base
  return { mode, since: reconnect ? 0 : since, library: reconnect ? undefined : library,
    batch: crypto.randomUUID(), changes: [...changes.values()], known }
}
export function validatePreview(p: Preview, b: Batch) {
  requireValid(text(p?.token) && text(p.library) && (!b.library || p.library === b.library) &&
    safe(p.rev) && p.rev >= b.since && safe(p.added) && safe(p.updated) &&
    Array.isArray(p.conflicts) && p.conflicts.every((c) => text(c?.id) && text(c.kind) &&
      text(c.title) && typeof c.local === 'string' && typeof c.server === 'string' && typeof c.both === 'boolean') &&
    Array.isArray(p.removals) && p.removals.every((r) => text(r?.key) && text(r.title) &&
      ['local', 'server'].includes(r.target)))
}
export function validateReceipt(r: Receipt, b: Commit, removals: Set<string>) {
  const sent = new Set(b.changes.map((c) => c.key))
  requireValid(r?.batch === b.batch && text(r.library) && r.library === b.library &&
    safe(r.rev) && r.rev >= b.since && safe(r.added) && safe(r.updated) && safe(r.removed) &&
    safe(r.pending) && Array.isArray(r.changes) && Array.isArray(r.accepted) &&
    r.accepted.every((k) => sent.has(k)) && (b.mode !== 'import' || !r.accepted.length) &&
    (b.mode !== 'export' || !r.changes.length) && (!r.removed || b.confirmRemovals))
  const keys = new Set<string>()
  for (const c of r.changes) {
    requireValid(c?.value !== undefined && !keys.has(c.key) &&
      (c.value !== null || (b.confirmRemovals && removals.has(c.key))) &&
      (b.mode === 'sync' || podcast(c.key)))
    keys.add(c.key)
    c.value = portable(c.key, c.value)
    if (c.value && /^(show|fav):/.test(c.key)) {
      const show = c.value as Show
      for (const e of show.episodes) e.feed_url = show.feed_url
    }
  }
  if (b.mode === 'import') {
    requireValid(Array.isArray(r.baseline) && r.baseline.length === keys.size)
    for (const row of r.baseline) {
      requireValid(row?.value !== undefined && keys.delete(row.key))
      row.value = portable(row.key, row.value)
      if (row.value && /^(show|fav):/.test(row.key)) {
        const show = row.value as Show
        for (const e of show.episodes) e.feed_url = show.feed_url
      }
    }
  }
}
// Validate the post-merge graph before opening a write transaction. A
// response may contain a note before its clip, or an episode inside a feed.
export function validateLinks(current: Map<string, unknown>, changes: Change[]) {
  if (!changes.length) return
  const incoming = new Map(changes.map(({ key, value }) => [key, value]))
  const read = (key: string) => incoming.has(key) ? incoming.get(key) : current.get(key)
  function hasEpisode(e: EpisodeKey) {
    if (read('episode:' + JSON.stringify([e.feed_url, e.guid]))) return true
    const show = read('fav:' + e.feed_url) as Show | undefined
    return show?.episodes.some((row) => row.guid === e.guid)
  }
  for (const key of new Set([...current.keys(), ...incoming.keys()])) {
    if (key.startsWith('note:')) {
      const n = read(key) as Note | undefined
      if (!n) continue
      if (n.target.kind === 'clip') {
        const parent = 'clip:' + n.target.id
        if (incoming.has(key) || incoming.has(parent)) requireValid(read(parent))
      } else if (incoming.has(key)) requireValid(hasEpisode(n.target.id))
    } else if (key.startsWith('clip:')) {
      const c = read(key) as Clip | undefined
      if (c && (incoming.has(key) || incoming.has('fav:' + c.episode.feed_url) ||
          incoming.has('episode:' + JSON.stringify([c.episode.feed_url, c.episode.guid]))))
        requireValid(hasEpisode(c.episode))
    }
  }
}
export function summary(s: Summary) {
  return [s.added + ' to add', s.updated + ' to update',
    ...(s.conflicts.length ? [s.conflicts.length + ' to resolve'] : []),
    ...(s.removals.length ? [s.removals.length + ' to remove'] : []),
  ].join(' · ')
}
