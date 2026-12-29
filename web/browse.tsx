import { useEffect, useRef, useState } from 'react'
import {
  Music2,
  Folder,
  Headphones,
  RefreshCw,
  ChevronLeft,
  ChevronDown,
  ChevronRight,
  Download,
  Star,
  MoreHorizontal,
  Play,
  Shuffle,
  Plus,
  Trash2,
  ListMusic,
} from 'lucide-react'
import {
  uid,
  navigate,
  type Playlist,
  all,
  edit,
  episodeEntry,
  episodeId,
  get,
  groups,
  localEntry,
  localLibrary,
  onServer,
  progress,
  save,
  show,
  state,
  toast,
  trackEntry,
  type Show,
  type Entry,
  type Track,
} from './data'
import {
  amount,
  Art,
  Filter,
  Hero,
  Row,
  Tabs,
  bytes,
  favorite,
  useHoldDrag,
  useSheet,
  type DropHit,
} from './common'
import { matches, refresh, search, searchApple } from './podcasts'
import { download, importMusic, moveImported, retry, uploadImported } from './downloads'
import { enqueue, playQueue, removeRow } from './player'

function ShowMenu({ s }: { s: Show }) {
  const sheet = useSheet(),
    rows = groups()
  const feed = s.feed_url
  let index = rows.findIndex((g) => g.Show === feed || g.Group?.shows.includes(feed))
  function apply() {
    edit({ groups: rows })
    sheet(null)
  }
  function detach() {
    if (rows[index].Group) rows[index].Group!.shows = rows[index].Group!.shows.filter((f) => f !== feed)
    else rows.splice(index, 1)
  }
  function move(delta: number) {
    const group = rows[index].Group
    const list = group ? group.shows : rows
    const from = group ? group.shows.indexOf(feed) : index,
      to = from + delta
    if (to < 0 || to >= list.length) return
    ;[list[from], list[to]] = [list[to], list[from]]
    apply()
  }
  return (
    <>
      <h2>{s.title}</h2>
      <div className="flex">
        <button className="sub" onClick={() => move(-1)}>
          Move up
        </button>
        <button className="sub" onClick={() => move(1)}>
          Move down
        </button>
      </div>
      {rows[index]?.Group && (
        <button
          className="action"
          onClick={() => {
            detach()
            rows.splice(index + 1, 0, { Show: feed })
            apply()
          }}
        >
          Remove from group
        </button>
      )}
      {rows.map((r, i) =>
        r.Group && i !== index ? (
          <button
            key={i}
            className="action"
            onClick={() => {
              detach()
              r.Group!.shows.push(feed)
              apply()
            }}
          >
            Move to {r.Group.name}
          </button>
        ) : null,
      )}
      <button
        className="action"
        onClick={() => {
          const name = prompt('New group name')?.trim()
          if (name) {
            detach()
            rows.push({ Group: { name, shows: [feed], collapsed: false } })
            apply()
          }
        }}
      >
        <Plus />
        New group
      </button>
      <button
        className="action danger"
        onClick={() => {
          favorite(s)
          sheet(null)
        }}
      >
        Remove favorite
      </button>
    </>
  )
}
function Favorites({ open }: { open: (s: Show) => void }) {
  const sheet = useSheet(),
    rows = groups()
  const card = (f: string) => {
    const s = show(f)
    if (!s) return null
    return (
      <div className="showcard" key={f}>
        <button onClick={() => open(s)}>
          <Art src={s.image_url} title={s.title} />
          <strong>{s.title}</strong>
        </button>
        <button aria-label={'Organize ' + s.title} onClick={() => sheet(<ShowMenu s={s} />)}>
          <MoreHorizontal size={17} />
        </button>
      </div>
    )
  }
  const blocks: React.ReactNode[] = []
  let loose: string[] = []
  function flush() {
    if (loose.length)
      blocks.push(
        <div key={'s' + blocks.length} className="shelf">
          {loose.map(card)}
        </div>,
      )
    loose = []
  }
  rows.forEach((r, i) => {
    const g = r.Group
    if (!g) {
      loose.push(r.Show)
      return
    }
    flush()
    function update() {
      edit({ groups: rows })
      sheet(null)
    }
    blocks.push(
      <section key={i}>
        <div className="flex">
          <button
            className="title"
            onClick={() => {
              g.collapsed = !g.collapsed
              update()
            }}
          >
            {g.collapsed ? <ChevronRight /> : <ChevronDown />}
            {g.name}
          </button>
          <button
            aria-label="Group options"
            onClick={() =>
              sheet(
                <>
                  <h2>{g.name}</h2>
                  <button
                    className="action"
                    onClick={() => {
                      g.name = prompt('Group name', g.name)?.trim() || g.name
                      update()
                    }}
                  >
                    Rename
                  </button>
                  {[-1, 1].map((n) => (
                    <button
                      key={n}
                      className="action"
                      disabled={!rows[i + n]}
                      onClick={() => {
                        rows.splice(i, 1)
                        rows.splice(i + n, 0, r)
                        update()
                      }}
                    >
                      Move {n === 1 ? 'down' : 'up'}
                    </button>
                  ))}
                  <button
                    className="action"
                    onClick={() => {
                      rows.splice(i, 1, ...g.shows.map((Show) => ({ Show })))
                      update()
                    }}
                  >
                    Ungroup
                  </button>
                </>,
              )
            }
          >
            <MoreHorizontal />
          </button>
        </div>
        {!g.collapsed && <div className="shelf">{g.shows.map(card)}</div>}
      </section>,
    )
  })
  flush()
  return <>{blocks}</>
}
export function Podcasts() {
  const [selected, choose] = useState<Show | null>(() => show(state.prefs.selected) || null),
    [q, Q] = useState(''),
    [filter, F] = useState(''),
    [results, R] = useState<Show[] | null>(null)
  const [busy, B] = useState(false),
    [multi, M] = useState(false),
    [picks, P] = useState<string[]>([]),
    [failed, Fail] = useState(false)
  const fav = all<Show>('fav'),
    s = selected && (get<Show>('fav:' + selected.feed_url) || selected)
  const [limit, L] = useState(60)
  const opening = useRef(0)
  useEffect(() => {
    const home = () => {
      choose(null)
      R(null)
      Q('')
    }
    window.addEventListener('podcasts-home', home)
    return () => window.removeEventListener('podcasts-home', home)
  }, [])
  async function open(show: Show, older = false, force = false) {
    const cached = get<Show>('fav:' + show.feed_url) || get<Show>('show:' + show.feed_url) || show
    const ticket = ++opening.current
    navigate('Podcasts', cached.feed_url)
    choose(cached)
    if (!older) {
      F('')
      M(false)
      P([])
      L(60)
    }
    Fail(false)
    B(true)
    if (!older) window.scrollTo(0, 0)
    try {
      const fresh = await refresh(cached, older, force || older)
      if (ticket !== opening.current) return
      choose((curr) => (curr?.feed_url === cached.feed_url ? fresh : curr))
    } catch (err) {
      if (ticket !== opening.current) return
      Fail(!cached.episodes.length)
      toast(cached.episodes.length ? 'Showing saved episodes' : err)
    } finally {
      if (ticket === opening.current) B(false)
    }
  }
  useEffect(() => {
    const current = state.prefs.selected && (show(state.prefs.selected) || selected)
    if (current) open(current)
  }, [])
  async function find() {
    const term = q.trim()
    if (!term) return R(null)
    if (/^https?:\/\//i.test(term))
      return open({ feed_url: term, title: term, author: '', description: '', episodes: [] })
    B(true)
    const local = fav.filter((t) => matches(t.title + ' ' + t.author, term))
    try {
      if (!navigator.onLine || (!state.credentials && local.length)) {
        R(local)
        return
      }
      const hits = await search(term)
      R([...local, ...hits.filter((t) => !local.some((s) => s.feed_url === t.feed_url))])
    } catch (err) {
      R(local)
      toast(local.length ? 'Searching saved shows' : err)
    } finally {
      B(false)
    }
  }
  async function findApple() {
    const term = q.trim()
    if (!term || !navigator.onLine || /^https?:\/\//i.test(term)) return
    B(true)
    try {
      R(await searchApple(term))
    } catch {
      toast('Could not reach Apple Podcasts. Try an RSS address or a saved show.')
    } finally {
      B(false)
    }
  }
  if (s) {
    const list = filter.trim() ? s.episodes.filter((e) => matches(e.title, filter)) : s.episodes
    const selected = list.filter((e) => picks.includes(e.guid))
    return (
      <>
        <div className="flex">
          <button
            onClick={() => {
              navigate('Podcasts', '')
              choose(null)
            }}
          >
            <ChevronLeft />
            Podcasts
          </button>
          <button aria-label="Refresh show" disabled={busy} onClick={() => open(s, false, true)}>
            <RefreshCw className={busy ? 'spin' : ''} size={19} />
          </button>
        </div>
        <section className="showhead">
          <Art src={s.image_url} title={s.title} />
          <div>
            <h2>{s.title}</h2>
            <p>{s.author}</p>
            {busy && <small>{s.episodes.length ? 'Refreshing…' : 'Loading episodes…'}</small>}
            {failed && !s.episodes.length && (
              <button className="sub" onClick={() => open(s, false, true)}>
                Retry
              </button>
            )}
            <button
              className="sub"
              aria-pressed={!!get('fav:' + s.feed_url)}
              onClick={() => favorite(s)}
            >
              <Star size={16} fill={get('fav:' + s.feed_url) ? 'currentColor' : 'none'} />
              {get('fav:' + s.feed_url) ? 'Favorited' : 'Favorite'}
            </button>
          </div>
        </section>
        {s.description && (
          <details>
            <summary>About this show</summary>
            <p>{s.description}</p>
          </details>
        )}
        <Filter placeholder="Filter episodes" value={filter} onChange={F} />
        <div className="flex">
          <h2>{amount(list.length, 'episode')}</h2>
          <button
            className="accent"
            onClick={() => {
              M(!multi)
              P([])
            }}
          >
            {multi ? 'Done' : 'Select'}
          </button>
        </div>
        {multi && (
          <div className="flex sticky">
            <button onClick={() => P(picks.length ? [] : list.map((e) => e.guid))}>
              {picks.length ? 'Clear' : 'Select all'}
            </button>
            <button
              className="primary"
              disabled={!selected.length}
              onClick={() => {
                download(...selected.map((e) => episodeEntry(e, s)))
                M(false)
                P([])
              }}
            >
              <Download size={18} />
              Download {selected.length}
            </button>
          </div>
        )}
        {list.slice(0, limit).map((e) => (
          <Row
            key={episodeId(e)}
            entry={episodeEntry(e, s)}
            s={s}
            checked={picks.includes(e.guid)}
            select={
              multi
                ? () =>
                    P(picks.includes(e.guid) ? picks.filter((id) => id !== e.guid) : [...picks, e.guid])
                : undefined
            }
            onPlay={() =>
              playQueue(
                list.map((t) => episodeEntry(t, s)),
                list.indexOf(e),
              )
            }
          />
        ))}
        <button
          className="sub wide"
          disabled={busy}
          onClick={() => (limit < list.length ? L(limit + 60) : open(s, true, true))}
        >
          {busy ? 'Loading…' : limit < list.length ? 'Show more' : 'Load older episodes'}
        </button>
      </>
    )
  }
  const fresh = fav
    .flatMap((s) => s.episodes.map((e) => ({ e, s })))
    .sort((a, b) => (b.e.published_secs || 0) - (a.e.published_secs || 0))
  const resume = fresh.filter(({ e }) => progress(e.audio_url).seconds > 0)
  return (
    <>
      <Hero
        title="Podcasts"
        info={
          fav.length
            ? amount(fav.length, 'favorite show') + ' · ' + amount(fresh.length, 'episode')
            : 'Your shows, wherever you listen.'
        }
        icon={<Headphones />}
      />
      <Filter
        placeholder="Search podcasts or paste RSS"
        onSubmit={find}
        value={q}
        onChange={(v) => {
          Q(v)
          if (!v) R(null)
        }}
      />
      {busy && <p>Searching…</p>}
      {results ? (
        <>
          <div className="flex">
            <h2>Search results</h2>
            <button
              onClick={() => {
                R(null)
                Q('')
              }}
            >
              Close
            </button>
          </div>
          {!results.length && <p>No shows found.</p>}
          {navigator.onLine && !!q.trim() && !/^https?:\/\//i.test(q.trim()) && (
            <button className="sub wide" disabled={busy} onClick={findApple}>
              Search Apple Podcasts
            </button>
          )}
          {results.map((t) => (
            <div className="row" key={t.feed_url}>
              <button className="rowbody" onClick={() => open(show(t.feed_url) || t)}>
                <Art src={t.image_url} title={t.title} />
                <span className="copy">
                  <strong>{t.title}</strong>
                  <small>{t.author}</small>
                </span>
              </button>
              <button
                aria-label="Favorite show"
                onClick={() => {
                  const existing = show(t.feed_url)
                  favorite(existing || t)
                  if (!existing) refresh(t).catch(toast)
                }}
              >
                <Star fill={get('fav:' + t.feed_url) ? 'currentColor' : 'none'} />
              </button>
            </div>
          ))}
        </>
      ) : (
        <>
          <div className="flex">
            <h2>Favorite shows</h2>
            {!!fav.length && (
              <button
                aria-label="Refresh favorites"
                disabled={busy}
                onClick={async () => {
                  B(true)
                  for (const t of fav) await refresh(t).catch(toast)
                  B(false)
                }}
              >
                <RefreshCw size={18} />
              </button>
            )}
          </div>
          {fav.length ? (
            <Favorites open={open} />
          ) : (
            <div className="empty">
              <Star />
              <h3>Find your first show</h3>
              <p>
                Paste an RSS link or connect your desktop favorites in Settings → Server on your
                computer.
              </p>
              {!state.credentials && (
                <button
                  className="primary"
                  onClick={() => {
                    state.prefs.tab = 'Settings'
                    save('prefs')
                  }}
                >
                  Set up Podcast Index
                </button>
              )}
            </div>
          )}
          {resume.length > 0 && (
            <>
              <h2>Keep listening</h2>
              {resume.slice(0, 3).map(({ s, e }) => (
                <Row key={episodeId(e)} entry={episodeEntry(e, s)} />
              ))}
            </>
          )}
          {fresh.length > 0 && (
            <>
              <h2>Latest episodes</h2>
              {fresh.slice(0, 25).map(({ s, e }) => (
                <Row key={episodeId(e)} entry={episodeEntry(e, s)} />
              ))}
            </>
          )}
        </>
      )}
    </>
  )
}
export function Queue() {
  const p = state.prefs
  return (
    <>
      <div className="flex">
        <h2>Queue · {p.queue.length}</h2>
        <button
          className="accent"
          disabled={!p.queue.length}
          onClick={() => {
            const name = prompt('Save playlist as')?.trim()
            if (name) {
              if (p.queue.every((t) => !t.episode && /^[a-f0-9]{64}$/.test(t.id) && onServer(t.id))) {
                const id = uid()
                edit({
                  ['playlist:' + id]: {
                    name,
                    id,
                    tracks: p.queue.map((t) => t.id),
                    modified_ms: Date.now(),
                  },
                })
                toast('Playlist saved for sync')
              } else {
                p.playlists.push({ name, entries: [...p.queue] })
                save('prefs')
                toast('Mixed playlist saved on this device')
              }
            }
          }}
        >
          Save playlist
        </button>
      </div>
      {p.queue.length > 0 && (
        <button
          className="sub"
          onClick={() => {
            if (confirm('Clear the queue?')) playQueue([])
          }}
        >
          Clear queue
        </button>
      )}
      {p.queue.map((e, i) => (
        <Row
          key={i}
          entry={e}
          onPlay={() => playQueue(p.queue, i)}
          actions={
            <button aria-label="Remove from queue" onClick={() => removeRow(i)}>
              <Trash2 size={18} />
            </button>
          }
        />
      ))}
      {!p.queue.length && <p>Choose a track or episode to start listening.</p>}
    </>
  )
}
function shuffle<T>(list: T[]) {
  const a = list.slice()
  for (let i = a.length - 1; i > 0; i--) {
    const j = Math.floor(Math.random() * (i + 1))
    ;[a[i], a[j]] = [a[j], a[i]]
  }
  return a
}
function musicEntry(t: Track): Entry {
  const local = state.downloads[t.hash]
  if (local?.imported && !onServer(t.hash)) return localEntry(local)
  return trackEntry(state.library.find((row) => row.hash === t.hash) || t)
}
function ImportMusic({ folder }: { folder: string }) {
  const input = useRef<HTMLInputElement>(null),
    sheet = useSheet()
  const [dest, D] = useState(folder.replace(/\/$/, '') || 'On this iPhone')
  return (
    <>
      <h2>Add from Files</h2>
      <p>
        Soundkeep copies the selected songs into this app so they play offline. The originals stay in
        Files until you delete them yourself. Keep a backup: iOS can reclaim app storage.
      </p>
      <label>
        Destination folder
        <input value={dest} onChange={(e) => D(e.target.value)} />
      </label>
      <input
        ref={input}
        type="file"
        hidden
        multiple
        accept="audio/*,.mp3,.m4a,.aac,.wav,.flac,.ogg,.opus"
        onChange={async (event) => {
          const files = [...(event.target.files || [])]
          event.target.value = ''
          if (!files.length) return
          const abort = new AbortController()
          toast('Copying ' + files.length + ' files…')
          try {
            const result = await importMusic(files, dest, abort.signal, (done, total, name) =>
              toast(name ? 'Copying ' + (done + 1) + ' of ' + total + ' · ' + name : 'Finishing…'),
            )
            sheet(null)
            toast(
              'Imported ' +
                result.imported.length +
                (result.skipped.length ? ', skipped ' + result.skipped.length + ' duplicates' : '') +
                (result.failed.length ? ', failed ' + result.failed.length : '') +
                (result.imported.length
                  ? '. Verified copies are in Soundkeep. Delete originals in Files only after you confirm playback.'
                  : ''),
            )
          } catch (err) {
            toast(err)
          }
        }}
      />
      <button className="primary" onClick={() => input.current?.click()}>
        Choose files
      </button>
    </>
  )
}
export function Library() {
  const tab = state.prefs.section,
    T = (v: string) => navigate('Library', v)
  const [folder, F] = useState(''),
    [q, Q] = useState(''),
    [limit, L] = useState(100),
    [select, S] = useState(false),
    [picks, P] = useState<string[]>([])
  const local = localLibrary()
  const catalog = [...state.library, ...local]
  const p = state.prefs,
    list = catalog.filter(
      (t) => t.path.startsWith(folder) && matches([t.path, t.title, t.artist, t.album].join(' '), q),
    )
  const downloads = Object.values(state.downloads),
    entries = list.map(musicEntry)
  const folders = [
    ...new Set(
      list
        .map((t) => t.path.slice(folder.length).split('/'))
        .filter((parts) => parts.length > 1)
        .map((parts) => parts[0]),
    ),
  ]
  const visible = list.filter((t) => q || !t.path.slice(folder.length).includes('/'))
  const sheet = useSheet()
  const localHere = visible.filter((t) => state.downloads[t.hash]?.imported)
  function dropMusic(ids: string[], hit: DropHit | null) {
    const moving = ids.filter((id) => state.downloads[id]?.imported)
    if (!moving.length || !hit) return
    if (hit.kind === 'folder') {
      moveImported(moving, (folder + hit.id).replace(/\/$/, ''))
      toast('Moved to ' + hit.id)
      return
    }
    if (hit.kind !== 'track' || moving.includes(hit.id)) return
    const name = prompt('Folder name')?.trim()
    if (!name) return
    const dest = (folder || '') + name
    moveImported([...moving, hit.id].filter((id) => state.downloads[id]?.imported), dest)
    toast('Created ' + name)
  }
  const over = useHoldDrag(tab === 'Music' && !select, dropMusic, picks)
  return (
    <>
      <Hero
        title="Library"
        info={amount(state.library.length, 'track') + ' · ' + amount(downloads.length, 'download')}
        icon={<Music2 />}
      />
      <Tabs items={['Music', 'Downloads', 'Queue', 'Playlists']} value={tab} change={T} />
      {tab === 'Music' && (
        <>
          <Filter placeholder="Find music or folders" value={q} onChange={Q} />
          <div className="flex">
            <button className="action accent" onClick={() => sheet(<ImportMusic folder={folder} />)}>
              Add from Files
            </button>
            <button
              className="accent right"
              onClick={() => {
                S(!select)
                P([])
              }}
            >
              {select ? 'Done' : 'Select'}
            </button>
          </div>
          {select && (
            <div className="flex sticky">
              <button onClick={() => P(picks.length ? [] : localHere.map((t) => t.hash))}>
                {picks.length ? 'Clear' : 'Select all'}
              </button>
              <button
                className="sub"
                disabled={!picks.length}
                onClick={() => {
                  const name = prompt('Move to folder', folder.replace(/\/$/, '') || 'On this iPhone')?.trim()
                  if (name) {
                    moveImported(picks, name)
                    P([])
                    S(false)
                  }
                }}
              >
                Move to
              </button>
              <button
                className="sub"
                disabled={!picks.length || !state.connected}
                onClick={async () => {
                  try {
                    const result = await uploadImported(picks)
                    toast(
                      'Uploaded ' +
                        result.uploaded.length +
                        (result.skipped.length ? ', already on server ' + result.skipped.length : '') +
                        (result.failed.length ? ', failed ' + result.failed.length : ''),
                    )
                    P([])
                  } catch (err) {
                    toast(err)
                  }
                }}
              >
                Upload to server
              </button>
              <button
                className="sub"
                onClick={() => {
                  const name = prompt('New folder name')?.trim()
                  if (!name) return
                  if (picks.length) moveImported(picks, (folder || '') + name)
                  else {
                    state.prefs.folders = [...new Set([...state.prefs.folders, (folder || '') + name])]
                    save('prefs')
                  }
                  P([])
                }}
              >
                New folder
              </button>
            </div>
          )}
          <div className="flex">
            {folder ? (
              <button
                className="title"
                onClick={() =>
                  F(
                    folder
                      .split('/')
                      .slice(0, -2)
                      .map((f) => f + '/')
                      .join(''),
                  )
                }
              >
                <ChevronLeft />
                {folder.split('/').at(-2)}
              </button>
            ) : (
              <h2>Music</h2>
            )}
            {!!entries.length && (
              <button
                aria-label="Folder actions"
                onClick={() =>
                  sheet(
                    <>
                      <h2>Folder actions</h2>
                      <button
                        className="action"
                        onClick={() => {
                          playQueue(entries)
                          sheet(null)
                        }}
                      >
                        <Play />
                        Play all
                      </button>
                      <button
                        className="action"
                        onClick={() => {
                          playQueue(shuffle(entries))
                          sheet(null)
                        }}
                      >
                        <Shuffle />
                        Shuffle tracks
                      </button>
                      <button
                        className="action"
                        onClick={() => {
                          playQueue(
                            shuffle([
                              ...new Set(list.map((t) => t.path.slice(0, t.path.lastIndexOf('/')))),
                            ]).flatMap((f) =>
                              list
                                .filter((t) => t.path.slice(0, t.path.lastIndexOf('/')) === f)
                                .map(trackEntry),
                            ),
                          )
                          sheet(null)
                        }}
                      >
                        <Shuffle />
                        Shuffle folders
                      </button>
                      <button
                        className="action"
                        onClick={() => {
                          enqueue(entries)
                          sheet(null)
                        }}
                      >
                        <Plus />
                        Add folder to queue
                      </button>
                      <button
                        className="action"
                        onClick={() => {
                          const ids = new Set(entries.map((e) => e.id))
                          for (let i = p.queue.length - 1; i >= 0; i--)
                            if (ids.has(p.queue[i].id)) removeRow(i)
                          sheet(null)
                        }}
                      >
                        <Trash2 />
                        Remove from queue
                      </button>
                      <button
                        className="action"
                        onClick={() => {
                          download(...entries)
                          sheet(null)
                        }}
                      >
                        <Download />
                        Make {entries.length} available offline
                      </button>
                    </>,
                  )
                }
              >
                <MoreHorizontal />
              </button>
            )}
          </div>
          {!q &&
            [...folders, ...(!folder ? state.prefs.folders.filter((f) => !f.includes('/')) : [])]
              .filter((f, i, all) => all.indexOf(f) === i)
              .map((f) => (
              <button
                key={f}
                className={'action' + (over === 'folder:' + f ? ' dropok' : '')}
                data-drop="folder"
                data-drop-id={f}
                onClick={() => {
                  F(folder + f + '/')
                  L(100)
                }}
              >
                <Folder />
                {f}
                <ChevronRight className="right" />
              </button>
            ))}
          {visible.slice(0, limit).map((t, i) => {
            const localTrack = !!state.downloads[t.hash]?.imported
            const checked = picks.includes(t.hash)
            return (
              <div
                key={t.path}
                className={over === 'track:' + t.hash ? 'dropok' : ''}
                data-hold={localTrack ? t.hash : undefined}
                data-drop={localTrack ? 'track' : undefined}
                data-drop-id={localTrack ? t.hash : undefined}
              >
                <Row
                  entry={musicEntry(t)}
                  extra={localTrack ? 'On this iPhone' : undefined}
                  select={
                    select && localTrack
                      ? () => P(checked ? picks.filter((id) => id !== t.hash) : [...picks, t.hash])
                      : undefined
                  }
                  checked={checked}
                  onPlay={() => playQueue(visible.map(musicEntry), i)}
                />
              </div>
            )
          })}
          {visible.length > limit && <button onClick={() => L(limit + 100)}>Show more</button>}
          {!list.length && (
            <div className="empty">
              <Folder />
              <h3>{q ? 'No matches' : 'Bring your music along'}</h3>
              <p>
                {q
                  ? 'Try another title.'
                  : 'Add songs from Files to keep them on this iPhone, or upload a folder from the desktop app.'}
              </p>
            </div>
          )}
        </>
      )}
      {tab === 'Queue' && <Queue />}
      {tab === 'Downloads' && (
        <>
          <div className="flex">
            <h2>On this device</h2>
            <small>{bytes(downloads.reduce((n, d) => n + d.size, 0))}</small>
          </div>
          {!!state.waiting.length && (
            <>
              <div className="flex">
                <h3>Pending · {state.waiting.length}</h3>
                <button onClick={retry}>Retry</button>
              </div>
              {state.waiting.map((e) => (
                <Row key={e.id} entry={e} />
              ))}
            </>
          )}
          {downloads.map(({ entry: e, size }, i) => (
            <Row
              key={e.id}
              entry={e}
              extra={bytes(size)}
              onPlay={() =>
                playQueue(
                  downloads.map((d) => d.entry),
                  i,
                )
              }
            />
          ))}
          {!downloads.length && !state.waiting.length && (
            <div className="empty">
              <Download />
              <h3>Listen offline</h3>
              <p>Tap the download icon beside a track, episode or clip to keep it here.</p>
            </div>
          )}
        </>
      )}
      {tab === 'Playlists' && (
        <>
          <h2>Playlists</h2>
          <SyncedPlaylists />
          {!p.playlists.length && !all('playlist').length && (
            <p>Save your queue to create a playlist.</p>
          )}
          {p.playlists.map((l, i) => (
            <div key={i} className="row">
              <button className="rowbody" onClick={() => playQueue(l.entries)}>
                <ListMusic />
                {l.name} · Local
              </button>
              <button
                aria-label="Playlist actions"
                onClick={() =>
                  sheet(
                    <>
                      <h2>{l.name}</h2>
                      <button
                        className="action"
                        onClick={() => {
                          l.name = prompt('Playlist name', l.name)?.trim() || l.name
                          save('prefs')
                          sheet(null)
                        }}
                      >
                        Rename
                      </button>
                      <button
                        className="action"
                        onClick={() => {
                          download(...l.entries)
                          sheet(null)
                        }}
                      >
                        Download playlist
                      </button>
                      <button
                        className="action danger"
                        onClick={() => {
                          if (confirm('Delete playlist?')) p.playlists.splice(i, 1)
                          save('prefs')
                          sheet(null)
                        }}
                      >
                        Delete playlist
                      </button>
                    </>,
                  )
                }
              >
                <MoreHorizontal />
              </button>
            </div>
          ))}
        </>
      )}
    </>
  )
}

function SyncedPlaylists() {
  const sheet = useSheet()
  const tracks = new Map(state.library.map((t) => [t.hash, trackEntry(t)]))
  const lists = all<Playlist>('playlist').sort((a, b) => a.name.localeCompare(b.name))
  return (
    <>
      {lists.map((l) => {
        const entries = l.tracks
          .map((h) => tracks.get(h) || state.downloads[h]?.entry)
          .filter((e): e is Entry => !!e)
        const missing = l.tracks.length - entries.length
        const key = 'playlist:' + l.id
        const saveList = (name: string, tracks: string[]) => {
          edit({ [key]: { ...l, name, tracks, modified_ms: Date.now() } })
          sheet(null)
        }
        return (
          <div className="row" key={l.id}>
            <button className="rowbody" disabled={!entries.length} onClick={() => playQueue(entries)}>
              <ListMusic />
              <span className="copy">
                <strong>{l.name}</strong>
                <small>
                  {amount(entries.length, 'track')}
                  {missing ? ' · ' + missing + ' unavailable' : ''}
                </small>
              </span>
            </button>
            <button
              aria-label={'Playlist actions for ' + l.name}
              onClick={() =>
                sheet(
                  <>
                    <h2>{l.name}</h2>
                    <button
                      className="action"
                      onClick={() => {
                        const name = prompt('Playlist name', l.name)?.trim()
                        if (name) saveList(name, l.tracks)
                      }}
                    >
                      Rename
                    </button>
                    <button
                      className="action"
                      disabled={!entries.length}
                      onClick={() => {
                        download(...entries)
                        sheet(null)
                      }}
                    >
                      <Download />
                      Download playlist
                    </button>
                    <button
                      className="action"
                      disabled={
                        !state.prefs.queue.length ||
                        state.prefs.queue.some((e) => e.episode || !onServer(e.id))
                      }
                      onClick={() => {
                        if (confirm('Replace all tracks with this queue?'))
                          saveList(
                            l.name,
                            state.prefs.queue.map((e) => e.id),
                          )
                      }}
                    >
                      Replace with queue
                    </button>
                    <button
                      className="action danger"
                      onClick={() => {
                        if (confirm('Delete this synced playlist?')) edit({ [key]: null })
                        sheet(null)
                      }}
                    >
                      Delete playlist
                    </button>
                  </>,
                )
              }
            >
              <MoreHorizontal />
            </button>
          </div>
        )
      })}
    </>
  )
}
