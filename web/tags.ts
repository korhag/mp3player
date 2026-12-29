import { parseBlob } from 'music-metadata'

self.onmessage = async ({ data }) => {
  try {
    const meta = await parseBlob(data, { duration: true })
    self.postMessage({
      title: meta.common.title || '',
      artist: meta.common.artist || '',
      album: meta.common.album || '',
      seconds: meta.format.duration || 0,
    })
  } catch {
    self.postMessage({ title: '', artist: '', album: '', seconds: 0 })
  }
}
