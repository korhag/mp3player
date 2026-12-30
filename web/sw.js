// Pin the selected release even when Safari replaces this worker.
const control = 'sk-control'
const release = (id) => 'sk-release-' + id
async function active() {
  const saved = await (await caches.open(control)).match('/selected')
  return saved && saved.json()
}
async function select(meta) {
  await (await caches.open(control)).put('/selected', new Response(JSON.stringify(meta)))
}
async function install(expected) {
  const meta = await (await fetch('/api/v1/release', { cache: 'no-store' })).json()
  if (expected && expected !== meta.id) throw Error('Release changed. Check again.')
  const dest = await caches.open(release(meta.id))
  await Promise.all(
    Object.entries(meta.integrity).map(async ([path, hash]) => {
      const res = await fetch('/release/' + meta.id + path, { cache: 'no-store' })
      if (!res.ok) throw Error('Could not download ' + path)
      const digest = await crypto.subtle.digest('SHA-256', await res.clone().arrayBuffer())
      if (Array.from(new Uint8Array(digest), (n) => n.toString(16).padStart(2, '0')).join('') !== hash)
        throw Error('Incomplete download')
      await dest.put(path, res)
    }),
  )
  const old = await active()
  await select({ id: meta.id, previous: old?.id })
}
self.addEventListener('install', (e) =>
  e.waitUntil(
    (async () => {
      if (!(await active())) await install()
      await self.skipWaiting()
    })(),
  ),
)
self.addEventListener('activate', (e) => e.waitUntil(self.clients.claim()))
self.addEventListener('message', (e) =>
  e.waitUntil(
    (async () => {
      try {
        if (e.data.type === 'update') await install(e.data.id)
        const meta = await active()
        if (e.data.type === 'rollback' && meta?.previous) await select({ id: meta.previous })
        if (e.data.type === 'clean' && meta) {
          for (const name of await caches.keys())
            if (
              name.startsWith('sk-release-') &&
              ![release(meta.id), release(meta.previous)].includes(name)
            )
              await caches.delete(name)
        }
        e.ports[0]?.postMessage({ ok: true, previous: meta?.previous })
      } catch (error) {
        e.ports[0]?.postMessage({ error: error.message })
      }
    })(),
  ),
)
self.addEventListener('fetch', (e) => {
  const url = new URL(e.request.url)
  if (
    url.origin !== self.location.origin ||
    e.request.method !== 'GET' ||
    url.pathname.startsWith('/api/') ||
    url.pathname.startsWith('/release/') ||
    url.pathname === '/manifest.webmanifest'
  )
    return
  e.respondWith(
    (async () => {
      const meta = await active()
      const path = e.request.mode === 'navigate' ? '/index.html' : url.pathname
      for (const id of [meta?.id, meta?.previous]) {
        if (!id) continue
        const found = await (await caches.open(release(id))).match(path)
        if (found) return found
      }
      return fetch(e.request)
    })(),
  )
})
