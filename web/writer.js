// Safari versions without createWritable can stream to a sync access
// handle on a dedicated worker instead of keeping a whole episode in RAM.
let handle
self.onmessage = async ({ data }) => {
  try {
    if (data.name) {
      const dir = await navigator.storage.getDirectory()
      const file = await dir.getFileHandle(data.name, { create: true })
      handle = await file.createSyncAccessHandle()
    } else if (data.chunk) {
      if (handle.write(data.chunk) !== data.chunk.byteLength) throw Error('Incomplete audio write')
    } else {
      if (data.close) handle.flush()
      handle.close()
    }
    self.postMessage({ ok: true })
  } catch (error) {
    self.postMessage({ error: error.message, name: error.name })
  }
}
