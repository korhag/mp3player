import { mkdtemp, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { once } from 'node:events'
import { createServer } from '../server/server.mjs'

export async function fixture(opts = {}) {
  const data = await mkdtemp(join(tmpdir(), 'soundkeep-test-'))
  const server = await createServer({ data, owner: 'test', localTest: true, ...opts })
  server.listen(0, '127.0.0.1')
  await once(server, 'listening')
  const url = 'http://127.0.0.1:' + server.address().port
  const api = (path, body) =>
    fetch(url + '/api/v1/' + path, {
      method: body ? 'POST' : 'GET',
      headers: { 'x-soundkeep': '1' },
      body: body ? JSON.stringify(body) : undefined,
    })
  async function close() {
    const closed = once(server, 'close')
    server.close()
    server.closeAllConnections()
    await closed
    await rm(data, { recursive: true, force: true })
  }
  return { data, url, api, close }
}
// A PCM container full of silence exercises actual decoding without external media.
export function silence(seconds = 45) {
  const samples = Math.max(1, Math.round(seconds * 8000))
  const data = samples * 2
  const bytes = Buffer.alloc(44 + data)
  bytes.write('RIFF')
  bytes.writeUInt32LE(36 + data, 4)
  bytes.write('WAVEfmt ', 8)
  bytes.writeUInt32LE(16, 16)
  bytes.writeUInt16LE(1, 20)
  bytes.writeUInt16LE(1, 22)
  bytes.writeUInt32LE(8000, 24)
  bytes.writeUInt32LE(16000, 28)
  bytes.writeUInt16LE(2, 32)
  bytes.writeUInt16LE(16, 34)
  bytes.write('data', 36)
  bytes.writeUInt32LE(data, 40)
  return bytes
}
export const feed_url = 'https://podcast.example/feed.xml'
export const episode = {
  feed_url,
  guid: 'ep1',
  audio_url: 'https://podcast.example/episode.wav',
  title: 'The night ferry',
  duration_secs: 45,
  published_secs: 1798387200,
}
export const show = {
  feed_url,
  title: 'Sounds of the City',
  author: 'City Radio',
  description: 'An audio guide to the waterfront.',
  episodes: [episode],
}
