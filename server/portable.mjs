// Project records to a closed schema before comparing, storing or returning them.
// Never copy an object from a browser, a legacy database or an import wholesale.
function check(condition, message = 'Invalid podcast metadata') {
  if (!condition) throw Object.assign(Error(message), { status: 400 })
}
const string = (s) => typeof s === 'string'
const text = (s) => string(s) && !!s.trim()
const uuid = (id) =>
  string(id) && id !== '00000000-0000-0000-0000-000000000000' &&
  /^[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}$/i.test(id)
const unsigned = (n) => Number.isSafeInteger(n) && n >= 0
function address(s) {
  if (!string(s) || !/^https?:\/\//i.test(s)) return false
  try {
    const url = new URL(s)
    return !url.username && !url.password
  } catch {
    return false
  }
}
function episodeKey(e) {
  check(address(e?.feed_url) && text(e.guid))
  return { feed_url: e.feed_url, guid: e.guid }
}
function audio(e) {
  check(text(e?.guid) && address(e.audio_url) && string(e.title) && unsigned(e.duration_secs) &&
    (e.published_secs == null || Number.isSafeInteger(e.published_secs)))
  return { guid: e.guid, audio_url: e.audio_url, title: e.title, duration_secs: e.duration_secs,
    ...(e.published_secs == null ? {} : { published_secs: e.published_secs }) }
}
function item(i) {
  check(i && ['show', 'episode', 'clip', 'note'].includes(i.kind))
  const { kind, id } = i
  if (kind === 'episode') return { kind, id: episodeKey(id) }
  check(kind === 'show' ? address(id) : uuid(id))
  return { kind, id }
}
function groups(rows) {
  const ids = new Set(), feeds = new Set()
  function feed(f) {
    check(address(f) && !feeds.has(f), 'Invalid or duplicate show in groups')
    feeds.add(f)
    return f
  }
  check(Array.isArray(rows))
  return rows.map((row) => {
    if (row?.Show) return { Show: feed(row.Show) }
    const g = row?.Group
    check(text(g?.name) && Array.isArray(g.shows) &&
      (g.collapsed === undefined || typeof g.collapsed === 'boolean'))
    if (g.id != null) {
      check(uuid(g.id) && !ids.has(g.id), 'Invalid or duplicate group ID')
      ids.add(g.id)
    }
    return { Group: { ...(g.id ? { id: g.id } : {}), name: g.name,
      collapsed: !!g.collapsed, shows: g.shows.map(feed) } }
  })
}
export function validKey(key) {
  check(text(key))
  if (key === 'groups' || key === 'imports') return
  const kind = key.split(':', 1)[0], suffix = key.slice(kind.length + 1)
  if (['show', 'fav', 'progress'].includes(kind)) check(address(suffix))
  else if (['star', 'episode'].includes(kind)) {
    let pair
    try { pair = JSON.parse(suffix) } catch { check(false) }
    check(Array.isArray(pair) && pair.length === 2 && address(pair[0]) && text(pair[1]) &&
      suffix === JSON.stringify(pair))
  } else check(['note', 'list', 'clip', 'playlist'].includes(kind) && uuid(suffix))
}
export function portable(key, v) {
  validKey(key)
  if (v === null) return null
  check(typeof v === 'object')
  const kind = key.split(':', 1)[0]
  if (kind === 'groups') return groups(v)
  if (kind === 'imports') {
    check(Array.isArray(v))
    return v.map(item)
  }
  if (kind === 'fav' || kind === 'show') {
    check(key === kind + ':' + v.feed_url && string(v.title) && string(v.author) &&
      (v.description === undefined || string(v.description)) &&
      (v.image_url == null || address(v.image_url)) && Array.isArray(v.episodes))
    return { feed_url: v.feed_url, title: v.title, author: v.author, description: v.description ?? '',
      image_url: v.image_url ?? null, episodes: v.episodes.map(audio) }
  }
  if (kind === 'star' || kind === 'episode') {
    const e = episodeKey(v)
    check(key === kind + ':' + JSON.stringify([e.feed_url, e.guid]))
    return kind === 'star' ? e : { ...e, ...audio(v) }
  }
  if (kind === 'progress') {
    check(typeof v.played === 'boolean' && Number.isFinite(v.seconds) && v.seconds >= 0)
    return { seconds: v.seconds, played: v.played }
  }
  check(key === kind + ':' + v.id && unsigned(v.modified_ms))
  const row = { id: v.id, modified_ms: v.modified_ms }
  if (kind === 'clip') {
    const { start_ms, end_ms } = v.range ?? {}
    check(text(v.title) && unsigned(start_ms) && unsigned(end_ms) && start_ms < end_ms)
    return { ...row, title: v.title, episode: episodeKey(v.episode), range: { start_ms, end_ms } }
  }
  if (kind === 'note') {
    check(text(v.text) && ['clip', 'episode'].includes(v.target?.kind))
    return { ...row, text: v.text, target: item(v.target) }
  }
  check(text(v.name))
  if (kind === 'list') {
    check(Array.isArray(v.members))
    return { ...row, name: v.name, members: v.members.map(item) }
  }
  check(Array.isArray(v.tracks) && v.tracks.every(h => string(h) && /^[a-f0-9]{64}$/.test(h)))
  return { ...row, name: v.name, tracks: v.tracks }
}
