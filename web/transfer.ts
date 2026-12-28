import {
  all,
  edit,
  episodeId,
  findEpisode,
  get,
  groups,
  itemKey,
  save,
  show,
  state,
  toast,
  type Clip,
  type Episode,
  type EpisodeKey,
  type Group,
  type Item,
  type List,
  type Note,
  type Show,
} from './data'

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
    ...state.prefs.imports,
  ])
}
export function favoritesFile() {
  return {
    format: 'soundkeep-favorites',
    version: 1,
    groups: groups(),
    shows: all<Show>('fav').map(({ episodes, ...s }) => ({
      ...s,
      image_url: s.image_url && validUrl(s.image_url) ? s.image_url : null,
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
  return file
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
  return b
}
function mergeRows<T extends { id: string; modified_ms: number }>(a: T[], b: T[]) {
  const map = new Map(a.map((row) => [row.id, row]))
  for (const row of b) {
    const old = map.get(row.id)
    const latest = old && old.modified_ms >= row.modified_ms ? old : row
    if (old && 'members' in old && 'members' in row)
      map.set(row.id, {
        ...latest,
        members: unique([...(old.members as Item[]), ...(row.members as Item[])]),
      })
    else map.set(row.id, latest)
  }
  return [...map.values()]
}
export function appendFile(json: string, more: Bundle) {
  const file = parse(json),
    a = file.resources,
    b = more.resources
  file.selection = unique([...file.selection, ...more.selection])
  file.favorite_shows = [...new Set([...file.favorite_shows, ...more.favorite_shows])]
  file.favorite_episodes = [
    ...new Map(
      [...file.favorite_episodes, ...more.favorite_episodes].map((e) => [episodeId(e), e]),
    ).values(),
  ]
  a.shows = [...new Map([...b.shows, ...a.shows].map((s) => [s.feed_url, s])).values()]
  a.episodes = [...new Map([...a.episodes, ...b.episodes].map((e) => [episodeId(e), e])).values()]
  a.clips = mergeRows(a.clips, b.clips)
  a.notes = mergeRows(a.notes, b.notes)
  a.lists = mergeRows(a.lists, b.lists)
  const primary = a.lists.find((l) => l.id === file.primary_list)
  if (primary) {
    primary.members = unique([...primary.members, ...more.selection])
    primary.modified_ms = Date.now()
  }
  return file
}
export function importFile(json: string) {
  const input = JSON.parse(json),
    patch: Record<string, unknown> = {}
  const layout = groups()
  if (input.format === 'soundkeep-favorites') {
    validate(input.version === 1 && Array.isArray(input.shows) && Array.isArray(input.groups))
    const newFeeds = new Set<string>()
    for (const s of input.shows as Show[]) {
      checkShow(s)
      if (!get('fav:' + s.feed_url)) {
        newFeeds.add(s.feed_url)
        patch['fav:' + s.feed_url] = { ...s, episodes: show(s.feed_url)?.episodes || [] }
      }
    }
    const used = new Set<Group>()
    for (const row of input.groups as Group[]) {
      if (row.Group) {
        const group = row.Group
        validate(typeof group.name === 'string' && Array.isArray(group.shows))
        const entries = group.shows.filter((f) => newFeeds.delete(f))
        const same = layout.find((g) => g.Group?.name === group.name && !used.has(g))
        if (same) {
          same.Group!.shows.push(...entries)
          used.add(same)
        } else if (entries.length)
          layout.push({ Group: { name: group.name, collapsed: !!group.collapsed, shows: entries } })
      } else if (newFeeds.delete(row.Show)) layout.push(row)
    }
    layout.push(...[...newFeeds].map((Show) => ({ Show })))
  } else {
    const b = parse(json),
      r = b.resources
    for (const s of r.shows) {
      if (!show(s.feed_url)) patch['show:' + s.feed_url] = s
      if (b.favorite_shows.includes(s.feed_url) && !get('fav:' + s.feed_url)) {
        patch['fav:' + s.feed_url] = show(s.feed_url) || s
        layout.push({ Show: s.feed_url })
      }
    }
    for (const e of r.episodes) patch['episode:' + episodeId(e)] = findEpisode(e) || e
    for (const e of b.favorite_episodes) patch['star:' + episodeId(e)] = e
    for (const [kind, rows] of [
      ['clip', r.clips],
      ['note', r.notes],
      ['list', r.lists],
    ] as const)
      for (const row of rows) {
        const key = kind + ':' + row.id,
          old = get<typeof row>(key)
        patch[key] = old ? mergeRows([old], [row])[0] : row
      }
    state.prefs.imports = unique([...state.prefs.imports, ...b.selection])
    save('prefs')
  }
  edit({ ...patch, groups: layout })
  toast('Collection imported')
}
export function saveJson(obj: unknown, name: string) {
  const a = document.createElement('a')
  a.download = name + '.json'
  a.href = URL.createObjectURL(new Blob([JSON.stringify(obj, null, 2)], { type: 'application/json' }))
  a.click()
  setTimeout(() => URL.revokeObjectURL(a.href), 60000)
}
