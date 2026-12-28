import { Mp3Encoder } from '@breezystack/lamejs'
import { MPEGDecoder } from 'mpg123-decoder'

self.onmessage = async ({ data }) => {
  const { audio, range, left, right } = data
  try {
    let encoder: Mp3Encoder | undefined
    const parts: BlobPart[] = []
    function pcm(a: Float32Array) {
      return Int16Array.from(a, (x) => Math.min(32767, Math.max(-32768, x * 32768)))
    }
    function encode(l: Float32Array, r: Float32Array, rate: number) {
      encoder ??= new Mp3Encoder(2, rate, 128)
      for (let i = 0; i < l.length; i += 1152) {
        const buf = encoder.encodeBuffer(pcm(l.subarray(i, i + 1152)), pcm(r.subarray(i, i + 1152)))
        if (buf.length) parts.push(new Uint8Array(buf))
      }
    }
    if (audio) {
      if (!audio.type.match(/mpeg|mp3|octet-stream/)) return self.postMessage({ decode: true })
      const decoder = new MPEGDecoder()
      await decoder.ready
      let time = 0
      for (let i = 0; i < audio.size && time < range.end_ms; i += 65536) {
        const { channelData, samplesDecoded, sampleRate } = decoder.decode(
          new Uint8Array(await audio.slice(i, i + 65536).arrayBuffer()),
        )
        if (!samplesDecoded) continue
        const start = Math.max(0, Math.round(((range.start_ms - time) * sampleRate) / 1000))
        const end = Math.min(samplesDecoded, Math.round(((range.end_ms - time) * sampleRate) / 1000))
        if (end > start)
          encode(
            channelData[0].subarray(start, end),
            (channelData[1] || channelData[0]).subarray(start, end),
            sampleRate,
          )
        time += (samplesDecoded * 1000) / sampleRate
      }
      decoder.free()
      if (!time) return self.postMessage({ decode: true })
    } else encode(left, right, 44100)
    if (!encoder) throw Error('Clip is outside this episode')
    parts.push(new Uint8Array((encoder as Mp3Encoder).flush()))
    self.postMessage({ blob: new Blob(parts, { type: 'audio/mpeg' }) })
  } catch (err) {
    self.postMessage({ error: (err as Error).message })
  }
}
