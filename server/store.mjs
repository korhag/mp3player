import { plan, digest } from './merge.mjs'
import { portable } from './portable.mjs'
import { DatabaseSync } from 'node:sqlite'
import { randomUUID } from 'node:crypto'
import { isDeepStrictEqual } from 'node:util'

export function requireThat(condition, message, status = 400) {
  if (!condition) throw Object.assign(Error(message), { status })
}

export function openStore(path) {
  const db = new DatabaseSync(path)
  db.exec(
    'PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL;' +
      'CREATE TABLE IF NOT EXISTS records(key TEXT PRIMARY KEY, value TEXT, rev INTEGER UNIQUE);' +
      'CREATE TABLE IF NOT EXISTS batches(id TEXT PRIMARY KEY);' +
      'CREATE TABLE IF NOT EXISTS library(id TEXT PRIMARY KEY, reviewed INTEGER DEFAULT 0);' +
      'CREATE TABLE IF NOT EXISTS removed(key TEXT PRIMARY KEY, value TEXT NOT NULL);' +
      'CREATE TABLE IF NOT EXISTS sync_receipts(batch TEXT PRIMARY KEY, request TEXT, reply TEXT);' +
      'CREATE TABLE IF NOT EXISTS metadata_backups(id INTEGER PRIMARY KEY, created INTEGER, data TEXT);' +
      'CREATE TABLE IF NOT EXISTS tracks(path TEXT PRIMARY KEY, hash TEXT, data TEXT);',
  )
  db.prepare('INSERT INTO library(id) SELECT ? WHERE NOT EXISTS(SELECT 1 FROM library)').run(randomUUID())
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
      if (changes.length && db.prepare('SELECT reviewed FROM library').get().reviewed)
        requireThat(false, 'Update Soundkeep to review changes before syncing.', 409)
      if (changes.length && accept.run(batch).changes)
        for (let { key, value } of changes) {
          value = portable(key, value)
          const old = get.get(key)
          const prior = old ? JSON.parse(old.value) : null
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
      changes: sinceQuery.all(since).map((r) => ({ key: r.key, value: portable(r.key, JSON.parse(r.value)) })),
    }
  }
  let library = db.prepare('SELECT id FROM library LIMIT 1').get().id
  const receipt = db.prepare('SELECT request, reply FROM sync_receipts WHERE batch=?')
  const previous = db.prepare('SELECT value FROM removed WHERE key=?')
  const entries = db.prepare('SELECT * FROM records ORDER BY rev')
  function readRows() {
    const rows = new Map()
    for (const {key, value, rev} of entries.iterate()) {
      const data = portable(key, JSON.parse(value))
      const old = data === null && previous.get(key)
      rows.set(key, { value: data, rev, previous: old ? portable(key, JSON.parse(old.value)) : undefined })
    }
    return rows
  }
  // A preview never enters the legacy write path. Bind the token to both the
  // request and this particular library and revision, including after a reset.
  function inspect(body) {
    const { since, batch, mode, changes, known } = body ?? {}
    const { rev } = head.get()
    requireThat(Number.isSafeInteger(since) && since >= 0 && typeof batch === 'string' &&
      batch.length > 0 && batch.length <= 100, 'Invalid sync request')
    requireThat((!body.library || body.library === library) && since <= rev,
      'Server library changed. Review the connection before syncing.', 409)
    return { library, rev, token: digest([library, rev, since, batch, mode, known, changes]) }
  }
  function preview(body) {
    const state = inspect(body)
    const { added, updated, conflicts, removals, serverWrites, localWrites } = plan(body, readRows())
    const metadata = [...serverWrites.keys(), ...localWrites.keys()].some(key => !/^(progress|playlist):/.test(key))
    return { ...state, added, updated, conflicts, removals, metadata }
  }
  function backup(rows) {
    const data = JSON.stringify([...rows].filter(([key]) => !/^(progress|playlist):/.test(key)))
    const { lastInsertRowid } = db.prepare(
      'INSERT INTO metadata_backups(created, data) VALUES(?,?)').run(Date.now(), data)
    requireThat(db.prepare('SELECT data FROM metadata_backups WHERE id=?').get(lastInsertRowid)?.data === data,
      'Could not verify metadata backup.', 500)
    db.exec('DELETE FROM metadata_backups WHERE id NOT IN (SELECT id FROM metadata_backups ORDER BY id DESC LIMIT 5)')
  }
  function commit(body) {
    const { batch, token, decisions, confirmRemovals, mode, since } = body ?? {}
    requireThat(typeof token === 'string' && typeof batch === 'string' && typeof confirmRemovals === 'boolean',
      'Missing reviewed changes')
    const request = digest([token, body.mode, since, body.changes, body.known, decisions, confirmRemovals])
    db.exec('BEGIN IMMEDIATE')
    try {
      const done = receipt.get(batch)
      if (done) {
        requireThat(done.request === request, 'This batch was already used. Review again.', 409)
        db.exec('COMMIT')
        return JSON.parse(done.reply)
      }
      const state = inspect(body)
      requireThat(state.token === token, 'The library changed. Review the latest changes.', 409)
      const rows = readRows()
      const result = plan(body, rows, decisions, confirmRemovals)
      const { serverWrites, localWrites, added, updated, removed, pending, accepted } = result
      const metadata = [...serverWrites.keys()].filter(key => !/^(progress|playlist):/.test(key))
      if (metadata.length && (mode === 'export' || metadata.length > 1 || removed ||
          metadata.includes('groups') || result.conflicts.length)) backup(rows)
      let rev = state.rev
      for (const [key, value] of serverWrites) {
        if (value === null && rows.get(key)?.value)
          db.prepare('INSERT OR REPLACE INTO removed VALUES(?,?)').run(key, JSON.stringify(rows.get(key).value))
        if (value !== null) db.prepare('DELETE FROM removed WHERE key=?').run(key)
        write.run(key, JSON.stringify(portable(key, value)), ++rev)
      }
      // The client resends unacknowledged keys, and the planner always checks
      // outstanding tombstones, even when older than this cursor. A one-way
      // transfer cannot consume the opposite incremental stream.
      const reply = { batch, library, rev: mode === 'sync' && !result.deferred ? rev : since,
        changes: [...localWrites].map(([key, value]) => ({key, value: portable(key, value)})),
        // An import can combine a pending local change with a server edit.
        // Only the remote version is a valid base for the next two-way sync.
        baseline: mode === 'import' ? [...localWrites.keys()].map(key =>
          ({ key, value: rows.get(key)?.value ?? null })) : [],
        accepted, added, updated, removed, pending }
      if (serverWrites.size) {
        db.prepare('INSERT INTO sync_receipts VALUES(?,?,?)').run(batch, request, JSON.stringify(reply))
        db.exec('UPDATE library SET reviewed=1')
      }
      db.exec('COMMIT')
      return reply
    } catch (error) {
      db.exec('ROLLBACK')
      throw error
    }
  }

  // Recovery is a local maintenance action, deliberately unavailable over
  // HTTP. Preserve later additions, and start a new history after a restore.
  function restore(id) {
    const stored = db.prepare('SELECT data FROM metadata_backups WHERE id=?').get(id)
    requireThat(stored, 'No such backup')
    const saved = JSON.parse(stored.data)
    db.exec('BEGIN IMMEDIATE')
    try {
      backup(readRows())
      let {rev} = head.get()
      for (const [key, row] of saved) {
        write.run(key, JSON.stringify(portable(key, row.value)), ++rev)
        db.prepare('DELETE FROM removed WHERE key=?').run(key)
        if (row.previous) db.prepare('INSERT INTO removed VALUES(?,?)').run(key, JSON.stringify(portable(key,row.previous)))
      }
      const nextId = randomUUID()
      db.prepare('UPDATE library SET id=?').run(nextId)
      db.exec('DELETE FROM sync_receipts; COMMIT')
      library = nextId
    } catch (error) {
      db.exec('ROLLBACK')
      throw error
    }
  }
  return { db, sync, preview, commit, restore }
}
