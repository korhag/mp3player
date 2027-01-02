import https from 'node:https'
import http from 'node:http'
import { lookup } from 'node:dns/promises'
import ipaddr from 'ipaddr.js'
import { pipeline } from 'node:stream/promises'
import { requireThat } from './store.mjs'

export function publicAddress(address) {
  const ip = ipaddr.process(address)
  return ip.range() === 'unicast' && (ip.kind() === 'ipv4' || ip.match(ipaddr.parse('2000::'), 3))
}

// Resolve each redirect separately. Pin the checked address for this connection.
async function request(url, headers, depth = 0) {
  requireThat(
    ['http:', 'https:'].includes(url.protocol) &&
      !url.port &&
      !url.username &&
      !url.password &&
      depth <= 6,
    'Unsupported podcast URL',
  )
  const host = url.hostname.replace(/^\[|\]$/g, '')
  const addresses = await lookup(host, { all: true, order: 'ipv4first' })
  requireThat(
    addresses.length && addresses.every((a) => publicAddress(a.address)),
    'Private podcast address',
    403,
  )
  const { address, family } = addresses[0]
  const stream = await new Promise((resolve, reject) => {
    const get = url.protocol === 'https:' ? https.get : http.get
    const req = get(
      url,
      {
        agent: false,
        headers,
        family,
        autoSelectFamily: false,
        lookup: (_name, _opts, done) => done(null, address, family),
      },
      resolve,
    )
    req.on('error', reject)
    req.setTimeout(25000, () => req.destroy(Error('Request timed out')))
  })
  if (stream.statusCode >= 300 && stream.statusCode < 400 && stream.headers.location) {
    stream.destroy()
    requireThat(!headers.Authorization, 'Unexpected Podcast Index redirect', 502)
    return request(
      new URL(stream.headers.location, url),
      { 'user-agent': headers['user-agent'] },
      depth + 1,
    )
  }
  return stream
}

export async function podcast({ url, kind, auth }, res, version) {
  requireThat(['rss', 'audio', 'index', 'image'].includes(kind), 'Invalid podcast request')
  const target = new URL(url)
  const headers = { 'user-agent': `Soundkeep/${version}` }
  if (kind === 'index') {
    requireThat(
      target.origin === 'https://api.podcastindex.org' &&
        ['/api/1.0/search/byterm', '/api/1.0/stats/current', '/api/1.0/episodes/byfeedurl'].includes(
          target.pathname,
        ),
      'Invalid API URL',
    )
    for (const h of ['Authorization', 'X-Auth-Key', 'X-Auth-Date']) headers[h] = auth[h]
  }
  const upstream = await request(target, headers)
  if (kind === 'index' && [401, 403].includes(upstream.statusCode)) {
    upstream.destroy()
    requireThat(false, 'Podcast Index rejected the key or secret.', 401)
  }
  const type = upstream.headers['content-type']?.split(';')[0] || ''
  const length = Number(upstream.headers['content-length'])
  if (
    upstream.statusCode !== 200 ||
    (kind === 'audio' && !/^(audio\/|video\/mp4|application\/(octet-stream|ogg))/.test(type)) ||
    (kind === 'image' && !/^image\/(png|jpeg|webp|gif|avif)$/.test(type))
  ) {
    upstream.destroy()
    requireThat(false, 'Podcast host refused this request', 502)
  }
  const limit = kind === 'audio' ? 2 ** 31 : 16 * 1024 * 1024
  if (length > limit) {
    upstream.destroy()
    requireThat(false, 'Podcast response too large', 413)
  }
  res.setHeader(
    'Content-Type',
    kind === 'rss' ? 'text/plain' : kind === 'index' ? 'application/json' : type,
  )
  if (length) res.setHeader('Content-Length', length)
  let bytes = 0
  upstream.on('data', (chunk) => {
    bytes += chunk.length
    if (bytes > limit) upstream.destroy()
  })
  await pipeline(upstream, res)
}
