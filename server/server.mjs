import http from 'node:http'
import { mkdir, readFile } from 'node:fs/promises'
import { join, resolve, extname } from 'node:path'
import { homedir } from 'node:os'
import { pathToFileURL } from 'node:url'
import { randomInt, randomBytes, createCipheriv, createDecipheriv } from 'node:crypto'
import QRCode from 'qrcode'
import { openStore, requireThat } from './store.mjs'
import { library, sendFile } from './media.mjs'
import { podcast } from './podcast.mjs'

async function body(req, max = 32 * 1024 * 1024, raw = false) {
  const chunks = []
  let size = 0
  for await (const chunk of req) {
    size += chunk.length
    requireThat(size <= max, 'Request too large', 413)
    chunks.push(chunk)
  }
  const data = Buffer.concat(chunks)
  if (raw) return data
  const sync = req.url.startsWith('/api/v1/sync')
  try {
    return JSON.parse(data, (k, v) =>
      k === 'local_path' || (sync && ['apiKey', 'api_key', 'secret', 'api_secret'].includes(k))
        ? undefined
        : v,
    )
  } catch {
    throw Object.assign(Error('Invalid JSON'), { status: 400 })
  }
}

// Single-use handoff, never included in the sync log or persisted to disk.
function pairing() {
  const key = randomBytes(32)
  let slot, timer
  return ({ code, apiKey, secret }) => {
    if (code !== undefined) {
      requireThat(
        slot && slot.expires > Date.now() && slot.attempts-- > 0 && code === slot.code,
        'Invalid or expired pairing code',
        403,
      )
      const { iv, tag, data } = slot
      slot = null
      const dec = createDecipheriv('aes-256-gcm', key, iv)
      dec.setAuthTag(tag)
      return JSON.parse(Buffer.concat([dec.update(data), dec.final()]))
    }
    requireThat(
      typeof apiKey === 'string' && apiKey && typeof secret === 'string' && secret,
      'Missing Podcast Index settings',
    )
    const iv = randomBytes(12)
    const enc = createCipheriv('aes-256-gcm', key, iv)
    const data = Buffer.concat([enc.update(JSON.stringify({ apiKey, secret })), enc.final()])
    slot = {
      code: String(randomInt(10000000, 100000000)),
      iv,
      data,
      tag: enc.getAuthTag(),
      expires: Date.now() + 300000,
      attempts: 5,
    }
    clearTimeout(timer)
    timer = setTimeout(() => {
      slot = null
    }, 300000).unref()
    return { code: slot.code }
  }
}
const types = {
  '.html': 'text/html; charset=utf-8',
  '.css': 'text/css',
  '.js': 'application/javascript',
  '.png': 'image/png',
  '.svg': 'image/svg+xml',
  '.webmanifest': 'application/manifest+json',
  '.wasm': 'application/wasm',
}

export async function createServer({
  data,
  owner,
  origin,
  localTest = false,
  roots = [],
  dist = 'dist',
}) {
  requireThat(
    owner && (localTest || /^https:\/\/[\w.-]+\.ts\.net(:\d+)?$/.test(origin)),
    'Configure SOUNDKEEP_OWNER and SOUNDKEEP_ORIGIN',
  )
  await mkdir(data, { recursive: true, mode: 0o700 })
  const { db, sync, preview, commit } = openStore(join(data, 'library.sqlite'))
  const music = await library(
    db,
    join(data, 'music'),
    roots.map((r) => resolve(r)),
  )
  const current = async () => JSON.parse(await readFile(join(dist, 'current.json'), 'utf8'))
  const pair = pairing()
  const server = http.createServer(async (req, res) => {
    function json(value, status = 200) {
      res.writeHead(status, { 'Content-Type': 'application/json' })
      res.end(JSON.stringify(value))
    }
    try {
      res.setHeader('Cache-Control', 'no-store')
      res.setHeader('X-Content-Type-Options', 'nosniff')
      res.setHeader('Referrer-Policy', 'no-referrer')
      res.setHeader('Cross-Origin-Resource-Policy', 'same-origin')
      res.setHeader(
        'Content-Security-Policy',
        "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; connect-src 'self' https: blob:; img-src 'self' data: blob: https:; media-src 'self' https: blob:; style-src 'self' 'unsafe-inline'; worker-src 'self' blob:; frame-ancestors 'none'; object-src 'none'; base-uri 'none'",
      )
      requireThat(
        localTest || req.headers['tailscale-user-login'] === owner,
        'Private Soundkeep server',
        403,
      )
      const site = localTest ? 'http://127.0.0.1:' + server.address().port : origin
      requireThat(
        req.headers.host === new URL(site).host && (!req.headers.origin || req.headers.origin === site),
        'Invalid origin',
        403,
      )
      const url = new URL(req.url, site)
      const p = url.pathname
      const args = Object.fromEntries(url.searchParams)
      const post = req.method === 'POST'
      if (!['GET', 'HEAD'].includes(req.method)) {
        requireThat(req.headers['x-soundkeep'] === '1', 'Invalid client', 403)
        if (post && p === '/api/v1/sync/preview') return json(preview(await body(req)))
        if (post && p === '/api/v1/sync/commit') return json(commit(await body(req)))
        if (post && p === '/api/v1/sync') return json(sync(await body(req)))
        if (post && p === '/api/v1/pair') return json(pair(await body(req, 4096)))
        if (post && p === '/api/v1/podcast') {
          const { version } = await current()
          return await podcast(await body(req, 16384), res, version)
        }
        if (post && p === '/api/v1/uploads') return json(await music.upload(await body(req, 8192)))
        if (req.method === 'PUT' && p === '/api/v1/uploads')
          return json(
            await music.upload(
              { ...args, total: Number(args.total), keep: args.keep === '1' || args.keep === 'true' },
              await body(req, 4194304, true),
            ),
          )
        return json({ error: 'Unsupported operation' }, 405)
      }
      if (p === '/api/v1/library') return json(music.list())
      const media = p.match(/^\/api\/v1\/(audio|cover)\/([a-f0-9]{64})$/)
      if (media) return await music.serve(req, res, media[2], media[1] === 'cover')
      if (p === '/api/v1/install.png') {
        res.writeHead(200, { 'Content-Type': 'image/png' })
        return res.end(await QRCode.toBuffer(site + '/', { width: 276 }))
      }
      const release = await current()
      if (p === '/api/v1/release') return json(release)
      if (p === '/api/v1/health')
        return json({ version: release.version, id: release.id, library: music.version(), sync: 2 })
      const exact = p.match(/^\/release\/([a-f0-9]{16})(\/.*)$/)
      const asset = exact?.[2] || (p === '/' ? '/index.html' : p)
      requireThat(/^\/(?:assets\/)?[\w.-]+$/.test(asset) && types[extname(asset)], 'Not found', 404)
      return await sendFile(req, res, join(dist, exact?.[1] || release.id, asset), types[extname(asset)])
    } catch (err) {
      if (res.headersSent) return res.destroy()
      const status = err.status || (err.code === 'ENOENT' ? 404 : 500)
      if (status === 500) console.warn('Request failed', err.code || err.name)
      json(
        { error: err.status ? err.message : status === 404 ? 'File unavailable' : 'Request failed' },
        status,
      )
    }
  })
  server.on('close', () => {
    music.close()
    db.close()
  })
  return server
}
if (process.argv[1] && pathToFileURL(resolve(process.argv[1])).href === import.meta.url) {
  process.umask(0o077)
  const {
    SOUNDKEEP_OWNER: owner,
    SOUNDKEEP_ORIGIN: origin,
    SOUNDKEEP_DATA: data = join(homedir(), '.local/share/soundkeep-server'),
    PORT = 8788,
  } = process.env
  const roots = process.env.SOUNDKEEP_MUSIC_ROOTS?.split(':').filter(Boolean) ?? [
    join(homedir(), 'Music/Soundkeep'),
  ]
  const server = await createServer({ owner, origin, data, roots, dist: process.env.SOUNDKEEP_DIST })
  server.listen(Number(PORT), '127.0.0.1', () => console.log('Soundkeep listening at ' + origin))
}
