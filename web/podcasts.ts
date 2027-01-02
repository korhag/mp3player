import { credentials, edit, episodeId, get, notify, request, save, show, state, type Credentials, type Show } from './data'

function safeUrl(raw: string | undefined | null, base?: string) {
  if (!raw) return ''
  try {
    const url = new URL(raw, base)
    return ['https:', 'http:'].includes(url.protocol) ? url.href : ''
  } catch {
    return ''
  }
}
export async function remote(
  url: string,
  kind: 'rss' | 'index' | 'audio' | 'image',
  auth?: Record<string, string>,
  signal?: AbortSignal,
) {
  if (!safeUrl(url)) throw Error('Unsupported podcast URL')
  try {
    if (url.startsWith('http:')) throw Error()
    const res = await fetch(url, {
      headers: auth,
      credentials: 'omit',
      cache: auth ? 'no-store' : 'default',
      redirect: auth ? 'error' : 'follow',
      signal: signal || AbortSignal.timeout(15000),
    })
    if (res.ok && res.body) return res
    if ((res.status === 401 || res.status === 403) && kind === 'index')
      throw Error(rejected)
  } catch (err) {
    if (signal?.aborted) throw err
    if ((err as Error).message === rejected) throw err
  }
  if (state.connected) return request('podcast', { url, kind, auth }, 25000, signal)
  throw Error('Host unavailable. Retry with Tailscale or import the file.')
}
const rejected = 'Podcast Index rejected the key or secret.'
const unavailable = 'Could not reach Podcast Index. Check your connection and retry.'
let generation = 0
function status(value: typeof state.podcastStatus, detail = '') {
  state.podcastStatus = value
  state.podcastDetail = detail
  notify()
}

// Verification is independent of Tailscale. A new pair only replaces the
// encrypted local copy once the signed API call has actually succeeded.
export async function verifyPodcast(candidate?: Credentials | string) {
  if (state.podcastStatus === 'Verifying' || (!candidate && !state.credentials)) return false
  const id = ++generation
  status('Verifying')
  let failure = typeof candidate === 'string' ? 'Pairing failed. Check the code and Tailscale.' : unavailable
  try {
    const keys: Credentials | null = typeof candidate === 'string'
      ? await (await request('pair', { code: candidate })).json()
      : candidate ?? state.credentials
    if (!keys?.apiKey || !keys?.secret) throw Error()
    failure = unavailable
    const result = await index('stats/current', {}, keys)
    if (id !== generation) return false
    const total = result?.stats?.feedCountTotal
    if (![true, 'true'].includes(result?.status) || !Number.isSafeInteger(total) || total < 0) {
      failure = 'Podcast Index did not return valid statistics.'
      throw Error()
    }
    if (candidate) {
      failure = 'Could not save the credentials securely. Check device storage.'
      await credentials({ apiKey: keys.apiKey, secret: keys.secret })
    }
    if (id !== generation) return false
    status('Connected')
    return true
  } catch (err) {
    if (id === generation)
      status('Connection failed', (err as Error).message === rejected ? rejected : failure)
    return false
  }
}

export async function forgetPodcast() {
  ++generation
  try {
    await credentials(null)
    status('Not configured')
  } catch {
    status('Connection failed', 'Could not remove credentials. Check device storage.')
  }
}

export function monitorPodcast() {
  const recheck = () => {
    if (state.credentials && state.podcastStatus !== 'Connected') void verifyPodcast()
  }
  window.addEventListener('online', recheck)
  window.addEventListener('offline', () => {
    if (state.podcastStatus === 'Connected') status('Connection failed', unavailable)
  })
  // If the direct request failed before the private proxy became available,
  // retry once when that route comes back.
  let retried = false
  window.addEventListener('soundkeep-online', () => {
    if (!retried && state.podcastDetail === unavailable) {
      retried = true
      recheck()
    }
  })
  recheck()
}

async function index(path: string, params: Record<string, string> = {}, keys = state.credentials) {
  const id = generation
  if (!keys) throw Error('Pair Podcast Index in Settings or paste an RSS address.')
  const date = String(Math.floor(Date.now() / 1000))
  const signature = await crypto.subtle.digest(
    'SHA-1',
    new TextEncoder().encode(keys.apiKey + keys.secret + date),
  )
  const auth = {
    'X-Auth-Key': keys.apiKey,
    'X-Auth-Date': date,
    Authorization: Array.from(new Uint8Array(signature), (v) => v.toString(16).padStart(2, '0')).join(
      '',
    ),
  }
  const endpoint = 'https://api.podcastindex.org/api/1.0/' + path + '?' + new URLSearchParams(params)
  try {
    const response = await remote(endpoint, 'index', auth)
    if (response.status !== 200) throw Error(unavailable)
    return await response.json()
  } catch (err) {
    if (path !== 'stats/current' && id === generation && keys === state.credentials &&
        state.podcastStatus !== 'Verifying' && (err as Error).message === rejected)
      status('Connection failed', rejected)
    throw err
  }
}
const clean = (str: string) =>
  String(str || '')
    .replace(/<[^>]*>/g, ' ')
    .replace(/\s+/g, ' ')
    .trim()
export async function search(query: string): Promise<Show[]> {
  const result = await index('search/byterm', { q: query.trim() })
  return (result.feeds || [])
    .slice(0, 25)
    .filter((f: any) => safeUrl(f.url))
    .map((f: any) => ({
      feed_url: f.url,
      title: String(f.title || 'Untitled show'),
      author: String(f.author || ''),
      description: clean(f.description),
      image_url: safeUrl(f.image || f.artwork) || null,
      episodes: [],
    }))
}
const field = (root: Element, name: string) =>
  [...root.children].find((n) => n.localName === name)?.textContent?.trim() || ''
export function parseFeed(xml: string, feed_url: string): Show {
  const channel = new DOMParser().parseFromString(xml, 'application/xml').querySelector('channel')
  if (!channel) throw Error('Could not read RSS')
  const image =
    [...channel.children]
      .find((e) => e.localName === 'image' && e.hasAttribute('href'))
      ?.getAttribute('href') || channel.querySelector('image url')?.textContent
  const episodes = [...channel.querySelectorAll('item')].flatMap((item) => {
    const audio_url = safeUrl(item.querySelector('enclosure')?.getAttribute('url'), feed_url)
    if (!audio_url) return []
    const duration = field(item, 'duration')
      .split(':')
      .reduce((n, x) => n * 60 + Number(x), 0)
    const date = Date.parse(field(item, 'pubDate'))
    return [
      {
        feed_url,
        audio_url,
        guid: field(item, 'guid') || audio_url,
        title: field(item, 'title') || 'Untitled episode',
        published_secs: Number.isFinite(date) ? Math.floor(date / 1000) : null,
        duration_secs: durationSeconds(duration),
      },
    ]
  })
  return {
    feed_url,
    title: field(channel, 'title') || 'Untitled show',
    author: field(channel, 'author') || field(channel, 'managingEditor'),
    image_url: safeUrl(image, feed_url) || null,
    description: clean(field(channel, 'description')),
    episodes,
  }
}
function durationSeconds(value: unknown) {
  const seconds = Math.round(Number(value))
  return Number.isSafeInteger(seconds) && seconds > 0 ? seconds : 0
}
// Keep the optional directory lookup separate from credentialed requests.
// Only a show chosen from an explicit Apple search can use this fallback.
const directoryIds = new Map<string, number>()
type DirectoryResult = {
  feedUrl?: string
  collectionId?: number
  collectionName?: string
  artistName?: string
  trackName?: string
  episodeGuid?: string
  episodeUrl?: string
  releaseDate?: string
  trackTimeMillis?: number
}
async function directory(
  path: 'search' | 'lookup',
  params: Record<string, string>,
): Promise<DirectoryResult[]> {
  const query = new URLSearchParams({ media: 'podcast', ...params })
  const res = await fetch('https://itunes.apple.com/' + path + '?' + query, {
    credentials: 'omit',
    signal: AbortSignal.timeout(12000),
  })
  if (!res.ok) throw Error('Apple Podcasts is unavailable')
  return (await res.json()).results
}
export async function searchApple(term: string): Promise<Show[]> {
  const results = await directory('search', { term, entity: 'podcast', limit: '25' })
  const feeds = new Map<string, Show>()
  for (const hit of results) {
    const url = hit.feedUrl
    if (!url || !safeUrl(url) || !hit.collectionId) continue
    directoryIds.set(url, hit.collectionId)
    feeds.set(url, {
      feed_url: url,
      title: hit.collectionName || url,
      author: hit.artistName || '',
      episodes: [],
      description: '',
    })
  }
  return [...feeds.values()]
}
async function directoryEpisodes(s: Show) {
  const id = directoryIds.get(s.feed_url)
  if (!id || !navigator.onLine) return
  const results = await directory('lookup', { id: String(id), entity: 'podcastEpisode', limit: '100' })
  const episodes = results.flatMap((row) => {
    const url = safeUrl(row.episodeUrl)
    if (!url || row.collectionId !== id) return []
    const date = Date.parse(row.releaseDate || '')
    return [
      {
        feed_url: s.feed_url,
        guid: String(row.episodeGuid || url),
        title: row.trackName || 'Untitled episode',
        audio_url: url,
        published_secs: Number.isFinite(date) ? Math.floor(date / 1000) : null,
        duration_secs: durationSeconds((row.trackTimeMillis || 0) / 1000),
      },
    ]
  })
  if (episodes.length) return { ...s, episodes }
}
const inflight = new Map<string, Promise<Show>>()
const refreshedAt = new Map<string, number>()
const FRESH_MS = 5 * 60 * 1000
export function refresh(s: Show, older = false, force = false) {
  const key = s.feed_url + (older ? ':older' : '')
  const cached = show(s.feed_url) || s
  if (!older && !force && cached.episodes.length && Date.now() - (refreshedAt.get(s.feed_url) || 0) < FRESH_MS)
    return Promise.resolve(cached)
  const pending = inflight.get(key)
  if (pending) return pending
  const job = loadShow(s, older).finally(() => inflight.delete(key))
  inflight.set(key, job)
  return job
}
async function loadShow(s: Show, older = false) {
  const feed_url = s.feed_url
  let next: Show
  try {
    if (older) throw Error()
    next = parseFeed(await (await remote(feed_url, 'rss')).text(), feed_url)
  } catch (err) {
    try {
      const result = await index('episodes/byfeedurl', { url: feed_url, max: '1000' })
      if (!result.items?.length) throw err
      const first = result.items[0]
      next = {
        ...s,
        title: String(s.title || first.feedTitle || feed_url),
        image_url: s.image_url || safeUrl(first.feedImage) || null,
        episodes: result.items
          .filter((e: any) => safeUrl(e.enclosureUrl))
          .map((e: any) => ({
            feed_url,
            guid: String(e.guid || e.enclosureUrl),
            title: String(e.title || 'Untitled episode'),
            audio_url: e.enclosureUrl,
            published_secs: Number.isSafeInteger(Number(e.datePublished))
              ? Number(e.datePublished)
              : null,
            duration_secs: durationSeconds(e.duration),
          })),
      }
    } catch {
      const fallback = await directoryEpisodes(s).catch(() => undefined)
      if (!fallback) {
        if (!state.connected && !state.refresh.includes(feed_url)) {
          state.refresh.push(feed_url)
          save('refresh')
        }
        throw older ? Error('Older episodes require Podcast Index') : err
      }
      next = fallback
    }
  }
  const seen = new Set<string>()
  next.episodes = [...next.episodes, ...(show(feed_url) || s).episodes]
    .filter((e) => {
      if (seen.has(e.guid) || seen.has(e.audio_url)) return false
      seen.add(e.guid)
      seen.add(e.audio_url)
      return true
    })
    .sort((a, b) => (b.published_secs || 0) - (a.published_secs || 0))
  if (get<Show>('fav:' + feed_url)) {
    const patch: Record<string, unknown> = { ['fav:' + feed_url]: next }
    for (const e of next.episodes)
      if (get('episode:' + episodeId(e))) patch['episode:' + episodeId(e)] = e
    edit(patch)
  }
  if (state.refresh.includes(feed_url)) {
    state.refresh = state.refresh.filter((u) => u !== feed_url)
    save('refresh')
  }
  if (!older) refreshedAt.set(feed_url, Date.now())
  return next
}
let retrying = false
window.addEventListener('soundkeep-online', async () => {
  if (retrying) return
  retrying = true
  try {
    for (const url of state.refresh.slice(0, 5))
      await refresh(
        show(url) || { feed_url: url, title: url, author: '', description: '', episodes: [] },
      ).catch(() => {})
  } finally {
    retrying = false
  }
})
export function matches(title: string, query: string) {
  if (!query.trim()) return true
  const words = title.toLocaleLowerCase().split(/[^\p{L}\p{N}]+/u)
  return query
    .toLocaleLowerCase()
    .trim()
    .split(/\s+/)
    .every(
      (q) =>
        !q ||
        words.some((w) => {
          if (w.includes(q)) return true
          if (q.length < 4 || Math.abs(q.length - w.length) > 1) return false
          let i = 0
          while (i < q.length && q[i] === w[i]) i++
          return q.slice(i + Number(q.length >= w.length)) === w.slice(i + Number(w.length >= q.length))
        }),
    )
}
