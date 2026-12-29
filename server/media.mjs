import { stat, lstat, realpath, readdir, rename, writeFile, unlink, mkdir } from 'node:fs/promises'
import { createReadStream, existsSync } from 'node:fs'
import { pipeline } from 'node:stream/promises'
import { createHash } from 'node:crypto'
import { execFile } from 'node:child_process'
import { promisify } from 'node:util'
import { basename, join, extname } from 'node:path'
import { parseFile } from 'music-metadata'
import { requireThat } from './store.mjs'

export async function sendFile(req, res, file, type) {
  const { size } = await stat(file)
  let start = 0,
    end = size - 1
  const headers = { 'Content-Type': type, 'Accept-Ranges': 'bytes' }
  const range = req.headers.range
  if (range) {
    const m = /^bytes=(\d*)-(\d*)$/.exec(range)
    if (m && m[1]) {
      start = Number(m[1])
      if (m[2]) end = Math.min(end, Number(m[2]))
    } else if (m && m[2]) start = Math.max(0, size - Number(m[2]))
    else start = size
    if (!Number.isSafeInteger(start) || !Number.isSafeInteger(end) || start > end) {
      res.writeHead(416, { 'Content-Range': 'bytes */' + size })
      return res.end()
    }
    headers['Content-Range'] = 'bytes ' + start + '-' + end + '/' + size
  }
  res.writeHead(range ? 206 : 200, { ...headers, 'Content-Length': end - start + 1 })
  if (req.method === 'HEAD') return res.end()
  await pipeline(createReadStream(file, { start, end }), res)
}

const size = (path) =>
  stat(path).then(
    (s) => s.size,
    (err) => {
      if (err.code === 'ENOENT') return 0
      throw err
    },
  )
const mime = {
  '.mp3': 'audio/mpeg',
  '.m4a': 'audio/mp4',
  '.mp4': 'audio/mp4',
  '.aac': 'audio/aac',
  '.wav': 'audio/wav',
  '.flac': 'audio/flac',
}
const extensions = new Set([...Object.keys(mime), '.alac', '.ogg', '.opus', '.caf', '.aif', '.aiff'])
const bundled = 'node_modules/@ffmpeg-installer/linux-x64/ffmpeg'
async function checksum(file) {
  const digest = createHash('sha256')
  for await (const buf of createReadStream(file)) digest.update(buf)
  return digest.digest('hex')
}
async function describe(file, path, hash, dir) {
  const ext = extname(path).toLowerCase()
  const tag = await parseFile(file, { duration: true }).catch(() => null)
  requireThat(tag?.format?.codec, 'Cannot read audio file', 422)
  const { common, format } = tag
  const art = common.picture?.find(
    (p) => ['image/jpeg', 'image/png', 'image/webp'].includes(p.format) && p.data.length < 6000000,
  )
  if (art) await writeFile(join(dir, hash + '.cover'), art.data)
  let type = mime[ext]
  if (!type) {
    // Derived files always belong to the server, never the indexed music folder.
    const binary = existsSync(bundled) ? bundled : 'ffmpeg'
    const out = join(dir, hash + '.mp3')
    if (!existsSync(out)) {
      try {
        await promisify(execFile)(
          binary,
          [
            '-nostdin',
            '-loglevel',
            'error',
            '-y',
            '-protocol_whitelist',
            'file',
            '-i',
            file,
            '-vn',
            '-b:a',
            '192k',
            out + '.part.mp3',
          ],
          { timeout: 600000 },
        )
        await rename(out + '.part.mp3', out)
      } catch {
        requireThat(false, 'Could not convert audio with FFmpeg', 422)
      }
    }
    type = 'audio/mpeg'
  }
  return {
    hash,
    path,
    title: common.title || basename(path).slice(0, -ext.length),
    artist: common.artist || '',
    album: common.album || '',
    seconds: format.duration || 0,
    cover: art?.format,
    type,
    converted: !mime[ext],
  }
}
export async function library(db, dir, roots = []) {
  await mkdir(dir, { recursive: true, mode: 0o700 })
  const lock = new Set()
  let revision,
    scanning,
    closed = false
  const changed = () => {
    revision = undefined
  }
  db.exec(
    'CREATE TABLE IF NOT EXISTS indexed(file TEXT PRIMARY KEY,stamp TEXT,hash TEXT,data TEXT); CREATE INDEX IF NOT EXISTS audioHash ON tracks(hash); CREATE INDEX IF NOT EXISTS localHash ON indexed(hash)',
  )
  const find = db.prepare('SELECT * FROM indexed WHERE file=?')
  const store = db.prepare('INSERT OR REPLACE INTO indexed VALUES(?,?,?,?)')
  const local = db.prepare('SELECT * FROM indexed WHERE hash=? LIMIT 1')
  const erase = db.prepare('DELETE FROM indexed WHERE file=?')
  const list = () =>
    db
      .prepare('SELECT data FROM tracks UNION ALL SELECT data FROM indexed')
      .all()
      .map((row) => JSON.parse(row.data))
      .sort((a, b) => a.path.localeCompare(b.path, undefined, { numeric: true }))
  const stamp = (s) => [s.ino, s.size, s.mtimeMs, s.ctimeMs].join(':')
  async function scan() {
    const seen = new Set()
    async function walk(directory, label) {
      for (const item of await readdir(directory, { withFileTypes: true })) {
        if (closed) return
        if (item.name.startsWith('.') || item.isSymbolicLink()) continue
        const file = join(directory, item.name),
          path = label + '/' + item.name
        try {
          if (item.isDirectory()) {
            await walk(file, path)
            continue
          }
          if (!item.isFile() || !extensions.has(extname(item.name).toLowerCase())) continue
          const current = stamp(await lstat(file))
          if (closed) return
          const cached = find.get(file)
          if (cached?.stamp !== current || JSON.parse(cached.data).path !== path) {
            if ((await realpath(file)) !== file) continue
            const hash = await checksum(file)
            const meta = await describe(file, path, hash, dir)
            if (closed || stamp(await lstat(file)) !== current) continue
            store.run(file, current, hash, JSON.stringify(meta))
            changed()
          }
          seen.add(file)
        } catch (err) {
          console.warn('Skipped unreadable music entry', err.code || err.name)
        }
      }
    }
    for (const [i, root] of roots.entries()) {
      try {
        if ((await realpath(root)) === root)
          await walk(root, 'Server/' + (roots.length > 1 ? i + 1 + ' · ' : '') + basename(root))
      } catch (err) {
        console.warn('Music folder unavailable', err.code || err.name)
      }
    }
    if (!closed)
      for (const { file } of db.prepare('SELECT file FROM indexed').all())
        if (!seen.has(file)) {
          erase.run(file)
          changed()
        }
  }
  function refresh() {
    return (scanning ??= scan().finally(() => {
      scanning = null
    }))
  }
  // Forget removed roots immediately, even if a large scan is still running.
  for (const { file } of db.prepare('SELECT file FROM indexed').all())
    if (!roots.some((root) => file.startsWith(root + '/'))) erase.run(file)
  const timer = roots.length
    ? setInterval(() => refresh().catch(() => console.warn('Library refresh failed')), 60000).unref()
    : null
  if (roots.length) refresh().catch(() => console.warn('Library refresh failed'))
  const byHash = db.prepare('SELECT data FROM tracks WHERE hash=? LIMIT 1')
  const byPath = db.prepare('SELECT hash FROM tracks WHERE path=?')
  const known = db.prepare('SELECT hash FROM tracks WHERE hash=? UNION SELECT hash FROM indexed WHERE hash=? LIMIT 1')
  async function upload({ hash, path, total, offset, keep }, bytes) {
    const ext = extname(path || '').toLowerCase()
    requireThat(
      /^[0-9a-f]{64}$/.test(hash) &&
        extensions.has(ext) &&
        path.length <= 2048 &&
        path.split('/').every((p) => p && p !== '.' && p !== '..' && !p.includes('\\')),
      'Invalid file',
    )
    requireThat(
      Number.isSafeInteger(total) && total > 0 && !lock.has(hash),
      'Invalid size or file busy',
      409,
    )
    lock.add(hash)
    try {
      if (keep) {
        if (known.get(hash, hash)) return { offset: total, existing: true }
        const taken = byPath.get(path)
        requireThat(!taken || taken.hash === hash, 'That path already belongs to another track', 409)
      }
      const file = join(dir, hash),
        tmp = file + '.part'
      let current = await size(tmp)
      const existing = await size(file)
      if (!existing) {
        if (bytes) {
          requireThat(
            Number(offset) === current && current + bytes.length <= total,
            'Offset changed. Retry upload.',
            409,
          )
          await writeFile(tmp, bytes, { flag: 'a' })
          current += bytes.length
        }
        if (current < total) return { offset: current }
        if ((await checksum(tmp)) !== hash) {
          await unlink(tmp)
          requireThat(false, 'Content mismatch. Retry upload.', 409)
        }
        await rename(tmp, file)
      } else requireThat(total === existing, 'Size mismatch', 409)
      let info = JSON.parse(byHash.get(hash)?.data || 'null')
      if (!info) info = await describe(file, path, hash, dir)
      if (keep) {
        const taken = byPath.get(path)
        requireThat(!taken || taken.hash === hash, 'That path already belongs to another track', 409)
        db.prepare('INSERT OR IGNORE INTO tracks VALUES(?,?,?)').run(
          path,
          hash,
          JSON.stringify({ ...info, path: 'Uploads/' + path }),
        )
      } else
        db.prepare('INSERT OR REPLACE INTO tracks VALUES(?,?,?)').run(
          path,
          hash,
          JSON.stringify({ ...info, path: 'Uploads/' + path }),
        )
      changed()
      return { offset: total }
    } finally {
      lock.delete(hash)
    }
  }
  return {
    upload,
    list,
    refresh,
    version: () =>
      (revision ??= createHash('sha256').update(JSON.stringify(list())).digest('hex').slice(0, 16)),
    close() {
      closed = true
      clearInterval(timer)
    },
    async serve(req, res, hash, cover) {
      const uploaded = byHash.get(hash)
      const row = uploaded || local.get(hash)
      const track = JSON.parse(row?.data || 'null')
      requireThat(track && (!cover || track.cover), 'Unknown track', 404)
      if (!uploaded)
        requireThat(
          (await realpath(row.file)) === row.file && stamp(await lstat(row.file)) === row.stamp,
          'Track changed. Refresh the library.',
          404,
        )
      const path = cover
        ? join(dir, hash + '.cover')
        : track.converted
          ? join(dir, hash + '.mp3')
          : uploaded
            ? join(dir, hash)
            : row.file
      return sendFile(req, res, path, cover ? track.cover : track.type)
    },
  }
}
