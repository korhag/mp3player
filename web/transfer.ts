import {
  all,
  backup,
  edit,
  episodeId,
  findEpisode,
  get,
  groups,
  itemKey,
  show,
  toast,
  uid,
  type Clip,
  type Episode,
  type EpisodeKey,
  type Group,
  type Item,
  type List,
  type Note,
  type Show,
} from './data'
import { portable } from '../server/portable.mjs'
import type { Choices, Conflict, Summary } from './sync'

type Bundle = {
  format: 'soundkeep-podcasts'
  version: 1
  selection: Item[]
  primary_list?: string
  favorite_shows: string[]
  favorite_episodes: EpisodeKey[]
  resources: { shows: Show[]; episodes: Episode[]; notes: Note[]; clips: Clip[]; lists: List[] }
}
export function unique(items: Item[]) {
  return [...new Map(items.map((i) => [itemKey(i), i])).values()]
}
export function savedItems() {
  const feeds = groups().flatMap((g) => g.Group?.shows || [g.Show!])
  return unique([
    ...feeds.map((id): Item => ({ kind: 'show', id })),
    ...all<EpisodeKey>('star').map((id): Item => ({ kind: 'episode', id })),
    ...all<Clip>('clip').map(({ id }): Item => ({ kind: 'clip', id })),
    ...all<Note>('note').map(({ id }): Item => ({ kind: 'note', id })),
    ...all<List>('list').flatMap((l) => l.members),
    ...(get<Item[]>('imports') || []),
  ])
}
export function favoritesFile() {
  return {
    format: 'soundkeep-favorites',
    version: 1,
    groups: portable('groups', groups()),
    shows: all<Show>('fav').map(({ feed_url, title, author, description, image_url }) => ({
      feed_url, title, author, description,
      image_url: image_url && validUrl(image_url) ? image_url : null,
    })),
  }
}
export function collectionFile(items: Item[], lists: List[] = [], primary_list?: string): Bundle {
  const selection = unique([...items, ...lists.flatMap((l) => l.members)])
  const file: Bundle = {
    format: 'soundkeep-podcasts',
    version: 1,
    selection,
    primary_list,
    favorite_shows: [],
    favorite_episodes: [],
    resources: { shows: [], episodes: [], clips: [], notes: [], lists },
  }
  const r = file.resources,
    seen = new Set<string>()
  function add(i: Item) {
    const key = itemKey(i)
    if (seen.has(key)) return
    seen.add(key)
    if (i.kind === 'show') {
      const s = show(i.id)
      if (s) {
        r.shows.push({ ...s, episodes: [] })
        return
      }
    } else if (i.kind === 'episode') {
      const e = findEpisode(i.id)
      if (e) {
        add({ kind: 'show', id: i.id.feed_url })
        r.episodes.push(e)
        return
      }
    } else if (i.kind === 'clip') {
      const c = get<Clip>(key)
      if (c) {
        add({ kind: 'episode', id: c.episode })
        r.clips.push(c)
        return
      }
    } else {
      const n = get<Note>(key)
      if (n) {
        add(n.target)
        r.notes.push(n)
        return
      }
    }
    throw Error('Missing saved source. Sync and try again.')
  }
  for (const i of selection) {
    add(i)
    if (i.kind === 'show' && get('fav:' + i.id)) file.favorite_shows.push(i.id)
    if (i.kind === 'episode' && get('star:' + episodeId(i.id))) file.favorite_episodes.push(i.id)
  }
  return project(file)
}
function project(b: Bundle): Bundle {
  const r = b.resources
  return {
    format: 'soundkeep-podcasts', version: 1,
    primary_list: b.primary_list,
    selection: portable('imports', b.selection),
    favorite_episodes: b.favorite_episodes.map((e) => portable('star:' + episodeId(e), e)),
    favorite_shows: b.favorite_shows.map((id) => portable('imports', [{ kind: 'show', id }])[0].id),
    resources: {
      shows: r.shows.map((s) => portable('show:' + s.feed_url, s)),
      episodes: r.episodes.map((e) => portable('episode:' + episodeId(e), e)),
      clips: r.clips.map((c) => portable('clip:' + c.id, c)),
      notes: r.notes.map((n) => portable('note:' + n.id, n)),
      lists: r.lists.map((l) => portable('list:' + l.id, l)),
    },
  }
}
const validId = (id: unknown) =>
  typeof id === 'string' &&
  id !== '00000000-0000-0000-0000-000000000000' &&
  /^[\da-f]{8}-(?:[\da-f]{4}-){3}[\da-f]{12}$/i.test(id)
function validUrl(u: string) {
  try {
    return typeof u === 'string' && /^https?:$/.test(new URL(u).protocol)
  } catch {
    return false
  }
}
function validate(ok: unknown): asserts ok {
  if (!ok) throw Error('Choose a valid Soundkeep JSON file (version 1).')
}
function checkShow(s: Show) {
  validate(
    validUrl(s.feed_url) &&
      typeof s.title === 'string' &&
      typeof s.author === 'string' &&
      typeof s.description === 'string' &&
      (!s.image_url || validUrl(s.image_url)),
  )
}
function parse(json: string): Bundle {
  const b: Bundle = JSON.parse(json)
  validate(b.format === 'soundkeep-podcasts' && b.version === 1)
  const ids = new Set<string>()
  const has = (i: Item) => ids.has(itemKey(i))
  const add = (i: Item) => {
    validate(!has(i))
    ids.add(itemKey(i))
  }
  const r = b.resources
  for (const s of r.shows) {
    checkShow(s)
    validate(s.episodes.length === 0)
    add({ kind: 'show', id: s.feed_url })
  }
  for (const e of r.episodes) {
    validate(
      has({ kind: 'show', id: e.feed_url }) &&
        typeof e.guid === 'string' &&
        e.guid.trim() &&
        validUrl(e.audio_url) &&
        typeof e.title === 'string' &&
        Number.isSafeInteger(e.duration_secs) &&
        e.duration_secs >= 0 &&
        (e.published_secs == null || Number.isSafeInteger(e.published_secs)) &&
        !('local_path' in e),
    )
    add({ kind: 'episode', id: e })
  }
  for (const row of [...r.clips, ...r.notes, ...r.lists])
    validate(validId(row.id) && Number.isSafeInteger(row.modified_ms) && row.modified_ms >= 0)
  for (const c of r.clips) {
    validate(
      c.title.trim() &&
        has({ kind: 'episode', id: c.episode }) &&
        Number.isSafeInteger(c.range.start_ms) &&
        Number.isSafeInteger(c.range.end_ms) &&
        c.range.start_ms >= 0 &&
        c.range.end_ms > c.range.start_ms,
    )
    add({ kind: 'clip', id: c.id })
  }
  for (const n of r.notes) {
    validate(n.text.trim() && ['clip', 'episode'].includes(n.target.kind) && has(n.target))
    add({ kind: 'note', id: n.id })
  }
  const listIds = new Set<string>()
  for (const l of r.lists) {
    validate(
      !listIds.has(l.id) &&
        l.name.trim() &&
        l.members.every(has) &&
        unique(l.members).length === l.members.length,
    )
    listIds.add(l.id)
  }
  const selected = new Set(b.selection.map(itemKey))
  validate(
    b.selection.every(has) &&
      (b.primary_list == null || listIds.has(b.primary_list)) &&
      b.favorite_shows.every((id) => selected.has(itemKey({ kind: 'show', id }))) &&
      b.favorite_episodes.every((id) => selected.has(itemKey({ kind: 'episode', id }))),
  )
  return project(b)
}
type Resolve = (c: Conflict) => Choices[string]
function mergeFavorites(input: { shows: Show[]; groups: Group[] }, resolve: Resolve) {
  validate(Array.isArray(input.shows) && Array.isArray(input.groups))
  const layout = groups()
  const patch: Record<string, unknown> = {}
  const sources = new Map(input.shows.map((s) => {
    checkShow(s)
    return [s.feed_url, portable('fav:' + s.feed_url, { ...s, episodes: [] })]
  }))
  const incoming = portable('groups', input.groups)
  const seen = new Set<string>()
  for (const row of incoming) {
    const group = row.Group
    const target = group && layout.find((g) => g.Group &&
      (group.id && g.Group.id ? g.Group.id === group.id : g.Group.name === group.name))
    const chosen = target?.Group || (group && { ...group, shows: [] as string[] })
    if (group && chosen && chosen.name !== group.name &&
      resolve({ kind: 'group', id: 'rename:' + group.id, title: 'Group name',
        local: chosen.name, server: group.name, both: false }) === 'server') chosen.name = group.name
    for (const f of group?.shows || [row.Show!]) {
      const source = sources.get(f)
      validate(source)
      seen.add(f)
      const current = layout.find((g) => g.Show === f || g.Group?.shows.includes(f))
      if (current && current.Group !== chosen) {
        const choice = resolve({ kind: 'group', id: 'group:' + f,
          title: show(f)?.title || source.title, local: current.Group?.name || 'Ungrouped',
          server: chosen?.name || 'Ungrouped', both: false })
        if (choice !== 'server') continue
        if (current.Group) current.Group.shows = current.Group.shows.filter((id) => id !== f)
        else layout.splice(layout.indexOf(current), 1)
      } else if (current) continue
      if (chosen) chosen.shows.push(f)
      else layout.push({ Show: f })
    }
    if (!target && chosen?.shows.length) layout.push({ Group: chosen })
  }
  for (const [feed, s] of sources) {
    if (get('fav:' + feed)) continue
    patch['fav:' + feed] = { ...s, episodes: show(feed)?.episodes || [] }
    if (!seen.has(feed)) layout.push({ Show: feed })
  }
  patch.groups = layout.filter((g) => !g.Group || g.Group.shows.length)
  return patch
}

const label = (r: Clip | Note | List) =>
  'range' in r ? r.title + ' · ' + r.range.start_ms / 1000 + '–' + r.range.end_ms / 1000 + ' s' :
  'text' in r ? r.text : r.name

// Copy related records as a graph. Remap clip IDs before note targets, then
// remap both when copying list membership and the original selection.
function mergeBundle(b: Bundle, local: Bundle | undefined, resolve: Resolve) {
  const incoming = structuredClone(b)
  const r = incoming.resources
  const ids = new Map<string, string>()
  function remap<T extends Item>(i: T): T {
    const id = ids.get(itemKey(i))
    return id ? { ...i, id } : i
  }
  function merge<T extends Clip | Note | List>(kind: string, rows: T[], existing: T[]) {
    const index = new Map(existing.map((o) => [o.id, o]))
    return rows.map((row) => {
      const old = index.get(row.id)
      if (!old) return row
      if ('members' in old && 'members' in row && old.name === row.name)
        return { ...old, members: unique([...old.members, ...row.members]),
          modified_ms: Math.max(old.modified_ms, row.modified_ms) }
      const key = kind + ':' + row.id
      const same = existing.find((o) =>
        JSON.stringify(portable(kind + ':' + o.id, { ...o, modified_ms: 0 })) ===
        JSON.stringify(portable(kind + ':' + o.id, { ...row, id: o.id, modified_ms: 0 })))
      if (same) {
        ids.set(key, same.id)
        return same
      }
      const choice = resolve({ kind, id: key, title: kind === 'clip' ? 'Clip edit' :
        kind === 'note' ? 'Note edit' : 'List name', local: label(old), server: label(row), both: true })
      if (choice !== 'both') return choice === 'local' ? old : row
      const id = uid()
      ids.set(key, id)
      return { ...row, id }
    })
  }
  r.clips = merge('clip', r.clips, local?.resources.clips ?? all<Clip>('clip'))
  r.notes = merge('note', r.notes.map((n) => ({ ...n, target: remap(n.target) })),
    local?.resources.notes ?? all<Note>('note'))
  r.lists = merge('list', r.lists.map((l) => ({ ...l, members: l.members.map(remap) })),
    local?.resources.lists ?? all<List>('list'))
  incoming.selection = incoming.selection.map(remap)
  if (incoming.primary_list)
    incoming.primary_list = ids.get('list:' + incoming.primary_list) || incoming.primary_list
  if (local) {
    const original = local.resources
    incoming.selection = unique([...incoming.selection, ...local.selection])
    incoming.favorite_shows = [...new Set([...incoming.favorite_shows, ...local.favorite_shows])]
    incoming.favorite_episodes = [...new Map([...incoming.favorite_episodes, ...local.favorite_episodes]
      .map((e) => [episodeId(e), e])).values()]
    r.shows = [...new Map([...r.shows, ...original.shows].map((s) => [s.feed_url, s])).values()]
    r.episodes = [...new Map([...r.episodes, ...original.episodes].map((e) => [episodeId(e), e])).values()]
    const byId = <T extends { id: string }>(a: T[], b: T[]) =>
      [...new Map([...a, ...b].map((o) => [o.id, o])).values()]
    r.clips = byId(original.clips, r.clips)
    r.notes = byId(original.notes, r.notes)
    r.lists = byId(original.lists, r.lists)
    const primary = r.lists.find((l) => l.id === incoming.primary_list)
    if (primary) {
      primary.members = unique([...primary.members, ...local.selection])
      primary.modified_ms = Date.now()
    }
  }
  return incoming
}
function bundlePatch(b: Bundle) {
  const patch: Record<string, unknown> = {}
  const layout = groups()
  const r = b.resources
  for (const s of r.shows) {
    if (!show(s.feed_url)) patch['show:' + s.feed_url] = s
    if (b.favorite_shows.includes(s.feed_url) && !get('fav:' + s.feed_url)) {
      patch['fav:' + s.feed_url] = show(s.feed_url) || s
      layout.push({ Show: s.feed_url })
    }
  }
  for (const e of r.episodes) patch['episode:' + episodeId(e)] = findEpisode(e) || e
  for (const e of b.favorite_episodes) patch['star:' + episodeId(e)] = e
  for (const [kind, rows] of [['clip', r.clips], ['note', r.notes], ['list', r.lists]] as const)
    for (const row of rows) patch[kind + ':' + row.id] = row
  patch.imports = unique([...(get<Item[]>('imports') || []), ...b.selection])
  patch.groups = layout
  return patch
}

export function reviewFile(json: string, append?: Bundle) {
  const input = JSON.parse(json)
  const favorites = input.format === 'soundkeep-favorites' && !append
  const bundle = favorites ? null : parse(json)
  validate(input.version === 1)
  const preview: Summary = { added: 0, updated: 0, conflicts: [], removals: [] }
  function prepare(resolve: Resolve) {
    return bundle ? bundlePatch(mergeBundle(bundle, append, resolve)) : mergeFavorites(input, resolve)
  }
  const patch = prepare((c) => {
    preview.conflicts.push(c)
    return 'local'
  })
  const before = Object.keys(patch).map((key) => [key, get(key)] as const)
  for (const [key, value] of before) {
    if (value === undefined) preview.added++
    else if (JSON.stringify(value) !== JSON.stringify(patch[key])) preview.updated++
  }
  return {
    preview,
    apply: async (choices: Choices) => {
      const resolve: Resolve = (c) => choices[c.id] || (c.both ? 'both' : 'local')
      if (append && bundle) {
        saveJson(mergeBundle(bundle, append, resolve), 'soundkeep-merged')
        return
      }
      await backup()
      if (before.some(([key, value]) => get(key) !== value))
        throw Error('Your library changed. Review this file again.')
      await edit(prepare(resolve))
      toast('Collection imported')
    },
  }
}
export function saveJson(obj: unknown, name: string) {
  const a = document.createElement('a')
  a.download = name + '.json'
  a.href = URL.createObjectURL(new Blob([JSON.stringify(obj, null, 2)], { type: 'application/json' }))
  a.click()
  setTimeout(() => URL.revokeObjectURL(a.href), 60000)
}
