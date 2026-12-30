import { build } from 'vite'
import sharp from 'sharp'
import { silenceWav } from '../web/silence.js'
import { createHash } from 'node:crypto'
import { mkdir, readFile, writeFile, readdir, rename, rm, mkdtemp, copyFile } from 'node:fs/promises'
import { existsSync } from 'node:fs'
import { resolve, join } from 'node:path'

const version = (await readFile('Cargo.toml', 'utf8')).match(/^version = "([^"]+)"/m)[1]
// Generate web tokens directly from the desktop's palette definitions.
const src = await readFile('src/theme/palettes.rs', 'utf8')
const labels = Object.fromEntries(
  [...src.matchAll(/ThemeId::(\w+) => "([^"]+)"/g)].map((m) => m.slice(1)),
)
const themes = Object.fromEntries(
  [...src.matchAll(/ThemeId::(\w+) => AppPalette \{([^}]+)\}/g)].map(([, id, fields]) => {
    const colors = Object.fromEntries(
      [...fields.matchAll(/(\w+): rgb\(0x([\da-fA-F_]+)\)/g)].map(([, k, v]) => [
        k,
        '#' + v.replaceAll('_', ''),
      ]),
    )
    if (!labels[id] || Object.keys(colors).length !== 8) throw Error('Invalid desktop palette ' + id)
    return [id, { label: labels[id], dark: fields.includes('is_dark: true'), colors }]
  }),
)
if (Object.keys(themes).length !== Number(src.match(/ALL: \[ThemeId; (\d+)/)[1]))
  throw Error('Missing themes')
await mkdir('dist', { recursive: true })
const dir = await mkdtemp(resolve('dist/.stage-'))
const put = (file, body) => writeFile(join(dir, file), body)
await build({
  root: resolve('web'),
  publicDir: false,
  define: { __THEMES__: JSON.stringify(themes) },
  worker: { format: 'es' },
  build: { outDir: dir, target: 'safari17', emptyOutDir: true, assetsInlineLimit: 0 },
})
const sizes = [180, 192, 512]
for (const size of sizes)
  await sharp('assets/icon.png')
    .resize(size, size)
    .flatten({ background: '#111111' })
    .png()
    .toFile(join(dir, 'icon-' + size + '.png'))
await sharp('assets/branding/logo.png').trim().resize({ width: 480 }).png().toFile(join(dir, 'logo.png'))
await put(
  'manifest.webmanifest',
  JSON.stringify({
    // A bare name, without a leading slash. On iOS 18.7 and 27.2 a path-form
    // id still let the Lock Screen open a different Home Screen web app.
    // https://bugs.webkit.org/show_bug.cgi?id=267810
    id: 'soundkeep',
    name: 'Soundkeep',
    short_name: 'Soundkeep',
    start_url: '/',
    scope: '/',
    display: 'standalone',
    background_color: '#101010',
    theme_color: '#101010',
    icons: sizes.map((size) => ({
      src: '/icon-' + size + '.png',
      sizes: size + 'x' + size,
      type: 'image/png',
    })),
  }),
)
await copyFile('web/sw.js', join(dir, 'sw.js'))
// WebKit on this desktop build rejects blob WAV, and the installed app needs
// the silent loop available offline. Keep the file inside the pinned release.
await writeFile(join(dir, 'silence.wav'), silenceWav(1))
const files = (await readdir(dir, { recursive: true, withFileTypes: true }))
  .filter((f) => f.isFile())
  .map((f) => join(f.parentPath, f.name).slice(dir.length).replaceAll('\\', '/'))
  .sort()
const hash = createHash('sha256').update(version)
for (const f of files) hash.update(f).update(await readFile(dir + f))
const id = hash.digest('hex').slice(0, 16)
await put(
  'index.html',
  (await readFile(join(dir, 'index.html'), 'utf8')).replace('__RELEASE__', version + '+' + id),
)
const integrity = {}
for (const f of files)
  integrity[f] = createHash('sha256')
    .update(await readFile(dir + f))
    .digest('hex')
if (existsSync('dist/' + id)) await rm(dir, { recursive: true })
else await rename(dir, 'dist/' + id)
await writeFile(dir + '.json', JSON.stringify({ version, id, integrity }))
await rename(dir + '.json', 'dist/current.json')
console.log('Published Soundkeep ' + version + '+' + id)
