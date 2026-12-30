// 8 kHz, 16-bit mono PCM. Tests and the keep-alive loop share this container.
export function silenceWav(seconds = 1) {
  const samples = Math.max(1, Math.round(seconds * 8000))
  const data = samples * 2
  const bytes = new Uint8Array(44 + data)
  const view = new DataView(bytes.buffer)
  const write = (offset, text) => {
    for (let i = 0; i < text.length; i++) bytes[offset + i] = text.charCodeAt(i)
  }
  write(0, 'RIFF')
  view.setUint32(4, 36 + data, true)
  write(8, 'WAVEfmt ')
  view.setUint32(16, 16, true)
  view.setUint16(20, 1, true)
  view.setUint16(22, 1, true)
  view.setUint32(24, 8000, true)
  view.setUint32(28, 16000, true)
  view.setUint16(32, 2, true)
  view.setUint16(34, 16, true)
  write(36, 'data')
  view.setUint32(40, data, true)
  return bytes
}
