import { DatabaseSync } from 'node:sqlite'
import { randomUUID } from 'node:crypto'
import { isDeepStrictEqual } from 'node:util'

export function requireThat(condition, message, status = 400) {
  if (!condition) throw Object.assign(Error(message), { status })
}

function validate(key, v) {
  requireThat(
    typeof key === 'string' &&
      (key === 'groups' || /^(fav|show|episode|star|note|clip|list|playlist|progress):.+/.test(key)),
    'Invalid record key',
  )
  if (v === null) return
  const kind = key.split(':')[0]
  const text = (x) => typeof x === 'string'
  const uuid = (id) => text(id) && /^[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}$/i.test(id)
  const unsigned = (n) => Number.isSafeInteger(n) && n >= 0
  const episode = (e) => text(e?.feed_url) && text(e.guid)
  const audio = (e) =>
    episode(e) &&
    text(e.audio_url) &&
    text(e.title) &&
    unsigned(e.duration_secs) &&
    (e.published_secs == null || Number.isSafeInteger(e.published_secs))
  const id = () => uuid(v.id) && key === kind + ':' + v.id && unsigned(v.modified_ms)
  let ok = false
  switch (kind) {
    case 'groups':
      ok =
        Array.isArray(v) &&
        v.every(
          (g) =>
            text(g?.Show) ||
            (text(g?.Group?.name) &&
              (g.Group.collapsed === undefined || typeof g.Group.collapsed === 'boolean') &&
              Array.isArray(g.Group.shows) &&
              g.Group.shows.every(text)),
        )
      break
    case 'show':
    case 'fav':
      ok =
        key === kind + ':' + v.feed_url &&
        text(v.feed_url) &&
        text(v.title) &&
        text(v.author) &&
        (v.description === undefined || text(v.description)) &&
        (v.image_url == null || text(v.image_url)) &&
        Array.isArray(v.episodes) &&
        v.episodes.every((e) => audio({ ...e, feed_url: v.feed_url }))
      break
    case 'episode':
    case 'star':
      ok =
        (kind === 'episode' ? audio(v) : episode(v)) &&
        key === kind + ':' + JSON.stringify([v.feed_url, v.guid])
      break
    case 'note':
      ok =
        id() &&
        text(v.text) &&
        (v.target?.kind === 'clip'
          ? uuid(v.target.id)
          : v.target?.kind === 'episode' && episode(v.target.id))
      break
    case 'clip':
      ok =
        id() &&
        text(v.title) &&
        episode(v.episode) &&
        Number.isSafeInteger(v.range?.start_ms) &&
        Number.isSafeInteger(v.range?.end_ms) &&
        v.range.start_ms >= 0 &&
        v.range.start_ms < v.range.end_ms
      break
    case 'playlist':
      ok =
        id() &&
        text(v.name) &&
        !!v.name.trim() &&
        Array.isArray(v.tracks) &&
        v.tracks.every((h) => typeof h === 'string' && /^[a-f0-9]{64}$/.test(h))
      break
    case 'list':
      ok =
        id() &&
        text(v.name) &&
        Array.isArray(v.members) &&
        v.members.every(
          (i) =>
            ['show', 'episode', 'clip', 'note'].includes(i?.kind) &&
            (i.kind === 'episode' ? episode(i.id) : i.kind === 'show' ? text(i.id) : uuid(i.id)),
        )
      break
    case 'progress':
      ok = typeof v.played === 'boolean' && Number.isFinite(v.seconds) && v.seconds >= 0
  }
  requireThat(ok, 'Invalid ' + kind + ' record')
}

export function openStore(path) {
  const db = new DatabaseSync(path)
  db.exec(
    'PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL;' +
      'CREATE TABLE IF NOT EXISTS records(key TEXT PRIMARY KEY, value TEXT, rev INTEGER UNIQUE);' +
      'CREATE TABLE IF NOT EXISTS batches(id TEXT PRIMARY KEY);' +
      'CREATE TABLE IF NOT EXISTS tracks(path TEXT PRIMARY KEY, hash TEXT, data TEXT);',
  )
  const head = db.prepare('SELECT IFNULL(MAX(rev),0) AS rev FROM records')
  const get = db.prepare('SELECT * FROM records WHERE key=?')
  const write = db.prepare('INSERT OR REPLACE INTO records VALUES(?,?,?)')
  const sinceQuery = db.prepare('SELECT * FROM records WHERE rev>? ORDER BY rev')
  const accept = db.prepare('INSERT OR IGNORE INTO batches VALUES(?)')
  function sync({ since, changes, batch }) {
    let { rev } = head.get()
    requireThat(
      Number.isSafeInteger(since) && since >= 0 && since <= rev,
      'Sync history changed. Reconnect the device.',
      409,
    )
    requireThat(
      Array.isArray(changes) && typeof batch === 'string' && batch.length <= 100,
      'Invalid sync request',
    )
    db.exec('BEGIN IMMEDIATE')
    try {
      if (changes.length && accept.run(batch).changes)
        for (let { key, value } of changes) {
          validate(key, value)
          const old = get.get(key)
          const prior = old ? JSON.parse(old.value) : null
          // Nested episodes in desktop favorites inherit their feed from the show.
          if (value && key.startsWith('fav:')) for (const e of value.episodes) delete e.feed_url
          if (isDeepStrictEqual(prior, value)) continue
          // A late offline edit must not resurrect a deleted object.
          if (old?.rev > since && /^(playlist|list|clip):/.test(key)) {
            const saved = value || prior
            if (saved) {
              const id = randomUUID(),
                kind = key.split(':')[0],
                name = kind === 'clip' ? 'title' : 'name'
              write.run(
                kind + ':' + id,
                JSON.stringify({ ...saved, id, [name]: 'Recovered · ' + saved[name] }),
                ++rev,
              )
            }
            if (value) continue
          }
          if (old?.rev > since && key.startsWith('note:')) {
            const saved = value || prior
            if (saved) {
              const id = randomUUID()
              write.run(
                'note:' + id,
                JSON.stringify({ ...saved, id, text: 'Recovered edit\n' + saved.text }),
                ++rev,
              )
            }
            if (value) continue
          }
          if (old?.rev > since && prior === null) continue
          if (prior && value && key.startsWith('fav:')) {
            const ids = new Set(value.episodes.map((e) => e.guid))
            value.episodes.push(...prior.episodes.filter((e) => !ids.has(e.guid)))
          }
          write.run(key, JSON.stringify(value), ++rev)
        }
      db.exec('COMMIT')
    } catch (err) {
      db.exec('ROLLBACK')
      throw err
    }
    return {
      rev,
      changes: sinceQuery.all(since).map((r) => ({ key: r.key, value: JSON.parse(r.value) })),
    }
  }
  return { db, sync }
}
