import { useEffect, useState, useRef, createContext, useContext, type ReactNode } from 'react'
import {
  Check,
  CloudDownload,
  Download,
  LoaderCircle,
  MoreHorizontal,
  Pause,
  Play,
  Search,
  Star,
  X,
  ListPlus,
  ArrowDownToLine,
  FileUp,
  TimerReset,
  Trash2,
  NotebookPen,
  Scissors,
  FolderPlus,
  CheckCircle2,
} from 'lucide-react'
import {
  groups,
  entryShow,
  state,
  edit,
  get,
  save,
  uid,
  source,
  keyOf,
  episodeId,
  progress,
  toast,
  itemKey,
  all,
  type Entry,
  type Target,
  type Show,
  type Episode,
  type Note,
  type List,
  type Item,
} from './data'
import { artwork, remove, storeFile, exportClip, download, transfers, cancel } from './downloads'
import { current, player, toggle, playQueue, enqueue } from './player'
export type Sheet = (contents: ReactNode) => void
export const Sheets = createContext<Sheet>(() => {})
export const useSheet = () => useContext(Sheets)
export type DropHit = { kind: string; id: string }
export function useHoldDrag(
  enabled: boolean,
  onDrop: (ids: string[], hit: DropHit | null) => void,
  chosen: string[] = [],
) {
  const drag = useRef<{ ids: string[]; x: number; y: number; hold: number; active: boolean } | null>(
    null,
  )
  const drop = useRef(onDrop),
    picks = useRef(chosen)
  drop.current = onDrop
  picks.current = chosen
  const [over, setOver] = useState('')
  useEffect(() => {
    if (!enabled) return
    const hit = (x: number, y: number) => {
      const node = document.elementFromPoint(x, y)?.closest('[data-drop]') as HTMLElement | null
      return node ? { kind: node.dataset.drop || '', id: node.dataset.dropId || '' } : null
    }
    const clear = () => {
      document.body.classList.remove('dragging')
      setOver('')
      drag.current = null
    }
    const start = (event: PointerEvent) => {
      const source = (event.target as HTMLElement).closest('[data-hold]') as HTMLElement | null
      if (!source || event.button) return
      const id = source.dataset.hold || ''
      drag.current = {
        ids: picks.current.includes(id) && picks.current.length ? picks.current : [id],
        x: event.clientX,
        y: event.clientY,
        hold: window.setTimeout(() => {
          if (!drag.current) return
          drag.current.active = true
          document.body.classList.add('dragging')
        }, 380),
        active: false,
      }
    }
    const move = (event: PointerEvent) => {
      const current = drag.current
      if (!current) return
      if (!current.active) {
        if (Math.hypot(event.clientX - current.x, event.clientY - current.y) > 12) {
          clearTimeout(current.hold)
          drag.current = null
        }
        return
      }
      event.preventDefault()
      const list = document.querySelector('main')
      if (!list) return
      const { top, bottom, height } = list.getBoundingClientRect()
      const edge = Math.min(72, height / 3)
      if (event.clientY < top + edge) list.scrollBy(0, -14)
      else if (event.clientY > bottom - edge) list.scrollBy(0, 14)
      const target = hit(event.clientX, event.clientY)
      setOver(target ? target.kind + ':' + target.id : '')
    }
    const end = (event: PointerEvent) => {
      const current = drag.current
      if (!current) return
      clearTimeout(current.hold)
      if (current.active) {
        event.preventDefault()
        drop.current(current.ids, hit(event.clientX, event.clientY))
      }
      clear()
    }
    const cancel = () => {
      if (drag.current) clearTimeout(drag.current.hold)
      clear()
    }
    document.addEventListener('pointerdown', start)
    document.addEventListener('pointermove', move, { passive: false })
    document.addEventListener('pointerup', end)
    document.addEventListener('pointercancel', cancel)
    return () => {
      cancel()
      document.removeEventListener('pointerdown', start)
      document.removeEventListener('pointermove', move)
      document.removeEventListener('pointerup', end)
      document.removeEventListener('pointercancel', cancel)
    }
  }, [enabled])
  return over
}
export const time = (n: number) => {
  n = Math.max(0, Math.floor(n || 0))
  return (
    (n >= 3600 ? Math.floor(n / 3600) + ':' : '') +
    String(Math.floor(n / 60) % 60).padStart(n >= 3600 ? 2 : 1, '0') +
    ':' +
    String(n % 60).padStart(2, '0')
  )
}
export const amount = (n: number, label: string) => n + ' ' + label + (n === 1 ? '' : 's')
export const bytes = (n: number) =>
  n >= 1e9 ? (n / 1e9).toFixed(1) + ' GB' : (n / 1e6).toFixed(1) + ' MB'
export function Art({ src, title = 'Soundkeep' }: { src?: string | null; title?: string }) {
  const [img, set] = useState('')
  useEffect(() => {
    set('')
    if (!src || !/^(https?:\/\/|\/api\/v1\/cover\/)/.test(src)) return
    let live = true,
      obj = ''
    artwork(src)
      .then((uri) => {
        if (live) {
          obj = uri
          set(uri)
        } else URL.revokeObjectURL(uri)
      })
      .catch(() => {
        if (live) set(src)
      })
    return () => {
      live = false
      if (obj) URL.revokeObjectURL(obj)
    }
  }, [src])
  const angle = [...title].reduce((v, c) => (v * 31 + c.charCodeAt(0)) % 360, 0)
  return (
    <span className="art" aria-hidden="true">
      {img ? (
        <img alt="" src={img} onError={() => set('')} />
      ) : (
        <span
          className="monogram"
          style={{
            background:
              'linear-gradient(' +
              angle +
              'deg, var(--surface_alt),color-mix(in srgb,var(--accent) 45%, var(--surface)))',
          }}
        >
          <b>{title.trim().slice(0, 1).toUpperCase()}</b>
        </span>
      )}
    </span>
  )
}
export function Filter({
  value,
  onChange,
  placeholder,
  onSubmit,
}: {
  value: string
  onChange: (s: string) => void
  placeholder: string
  onSubmit?: () => void
}) {
  return (
    <form
      className="filter"
      onSubmit={(e) => {
        e.preventDefault()
        onSubmit?.()
      }}
    >
      <Search size={19} />
      <input
        aria-label={placeholder}
        value={value}
        placeholder={placeholder}
        onChange={(e) => onChange(e.target.value)}
        enterKeyHint="search"
      />
      {value && (
        <button type="button" aria-label="Clear" onClick={() => onChange('')}>
          <X size={17} />
        </button>
      )}
      {onSubmit && (
        <button aria-label="Search" className="accent">
          Go
        </button>
      )}
    </form>
  )
}
export function Hero({
  title,
  info,
  icon,
  children,
}: {
  title: string
  info: string
  icon: ReactNode
  children?: ReactNode
}) {
  return (
    <section className="hero">
      <div aria-hidden="true" className="wave">
        {Array.from({ length: 55 }, (_, i) => (
          <i
            key={i}
            style={{ height: 10 + 70 * Math.cos(i * 0.32) ** 2 * (0.6 + 0.4 * Math.cos(i * 2.1)) + '%' }}
          />
        ))}
      </div>
      <div className="record">
        <div>{icon}</div>
      </div>
      <div className="heroText">
        <h1>{title}</h1>
        <p>{info}</p>
        {children}
      </div>
    </section>
  )
}
export function Tabs({
  items,
  value,
  change,
}: {
  items: string[]
  value: string
  change: (s: string) => void
}) {
  return (
    <div className="tabs">
      {items.map((t) => (
        <button key={t} aria-pressed={value === t} onClick={() => change(t)}>
          {t}
        </button>
      ))}
    </div>
  )
}
export function DownloadButton({ entry: e }: { entry: Entry }) {
  const job = transfers.get(e.id),
    queued = state.waiting.some((r) => r.id === e.id),
    done = state.downloads[e.id]
  const label = done ? 'Remove download' : queued ? 'Cancel download' : 'Download'
  return (
    <button
      className={done ? 'accent' : 'icon'}
      aria-label={label + ' ' + e.title}
      title={label}
      onClick={() => {
        if (done) {
          if (
            confirm(
              state.downloads[e.id]?.imported
                ? 'Remove this imported copy from Soundkeep? The original file in Files is not deleted.'
                : 'Remove this download from this device?',
            )
          )
            remove(e.id)
        } else if (queued) cancel(e.id)
        else download(e)
      }}
    >
      {done ? (
        <CheckCircle2 size={19} />
      ) : job ? (
        <span className="load">
          <LoaderCircle size={22} className="spin" />
          {Math.round(job.fraction * 100)}%
        </span>
      ) : queued ? (
        <CloudDownload size={20} />
      ) : (
        <Download size={19} />
      )}
    </button>
  )
}
export function favorite(s: Show) {
  const key = 'fav:' + s.feed_url
  const rows = groups()
  const next = get(key)
    ? rows.flatMap((r): typeof rows => {
        if (!r.Group) return r.Show === s.feed_url ? [] : [r]
        const shows = r.Group.shows.filter((f) => f !== s.feed_url)
        return shows.length ? [{ Group: { ...r.Group, shows } }] : []
      })
    : [...rows, { Show: s.feed_url }]
  edit({ [key]: get(key) ? null : s, groups: next, ['show:' + s.feed_url]: { ...s, episodes: [] } })
}
export function star(e: Episode, s: Show) {
  const k = 'star:' + episodeId(e)
  edit({ ...source(s, e), [k]: get(k) ? null : keyOf(e) })
}
export function Row({
  entry: e,
  onPlay,
  actions,
  extra,
  s,
  select,
  checked,
}: {
  entry: Entry
  onPlay?: () => void
  actions?: ReactNode
  extra?: string
  s?: Show
  select?: () => void
  checked?: boolean
}) {
  const sheet = useSheet()
  const active = current()?.id === e.id
  const p = e.episode && !e.clip ? progress(e.url) : null
  const info = [
    e.episode?.published_secs && !e.clip
      ? new Date(e.episode.published_secs * 1000).toLocaleDateString(undefined, {
          day: 'numeric',
          month: 'short',
        })
      : '',
    extra || e.artist,
    p?.played
      ? 'Played'
      : p?.seconds
        ? time(p.seconds) + ' / ' + time(e.duration)
        : e.duration
          ? time(e.duration)
          : '',
  ]
    .filter(Boolean)
    .join(' · ')
  return (
    <div className={'row ' + (active ? 'active' : '')}>
      <button
        className="rowbody"
        onClick={select || (() => (active ? toggle() : onPlay ? onPlay() : playQueue([e])))}
      >
        <span className="thumb">
          <Art src={e.art} title={e.title} />
          <span>
            {select ? (
              checked ? (
                <Check />
              ) : null
            ) : active && player.playing ? (
              <Pause size={16} />
            ) : (
              <Play size={16} />
            )}
          </span>
        </span>
        <span className="copy">
          <strong>{e.title}</strong>
          <small>{info}</small>
          {!!p?.seconds && !!e.duration && (
            <i
              className="progress"
              style={{ width: Math.min(100, (100 * p.seconds) / e.duration) + '%' }}
            />
          )}
        </span>
      </button>
      {actions ||
        (!select && (
          <>
            <DownloadButton entry={e} />
            <button
              aria-label={'Options for ' + e.title}
              onClick={() => sheet(<Options entry={e} context={s} />)}
            >
              <MoreHorizontal size={20} />
            </button>
          </>
        ))}
    </div>
  )
}
export function Editor({
  entry: e,
  context,
  mode,
  note,
  start,
  end,
}: {
  entry: Entry
  context?: Show
  mode: 'note' | 'clip'
  note?: Note
  start?: number
  end?: number
}) {
  const sheet = useSheet()
  const clip = mode === 'clip' ? e.clip : undefined
  const [value, set] = useState(note?.text ?? clip?.title ?? '')
  const [memo, setMemo] = useState('')
  const [a, A] = useState(String(start ?? (clip?.range.start_ms || 0) / 1000))
  const [b, B] = useState(String(end ?? (clip?.range.end_ms || 30000) / 1000))
  const ep = e.episode!,
    s = context || entryShow(e)
  function submit() {
    const id = note?.id || clip?.id || uid(),
      modified_ms = Math.max(Date.now(), (note?.modified_ms || clip?.modified_ms || 0) + 1)
    const patch: Record<string, unknown> = s ? source(s, ep) : {}
    if (mode === 'note') {
      const target: Target = e.clip
        ? { kind: 'clip', id: e.clip.id }
        : { kind: 'episode', id: keyOf(ep) }
      if (!value.trim()) return toast('Write a note first')
      patch['note:' + id] = { id, text: value.trim(), target, modified_ms }
    } else {
      const range = { start_ms: Math.round(Number(a) * 1000), end_ms: Math.round(Number(b) * 1000) }
      if (
        !Number.isFinite(range.start_ms + range.end_ms) ||
        range.start_ms < 0 ||
        range.start_ms >= range.end_ms ||
        (ep.duration_secs && range.end_ms > ep.duration_secs * 1000)
      )
        return toast('Check your start and end times')
      patch['clip:' + id] = {
        id,
        title: value.trim() || ep.title,
        episode: keyOf(ep),
        range,
        modified_ms,
      }
      if (memo.trim()) {
        const nid = uid()
        patch['note:' + nid] = { id: nid, text: memo.trim(), target: { kind: 'clip', id }, modified_ms }
      }
      if (clip && JSON.stringify(clip.range) !== JSON.stringify(range)) remove(e.id)
    }
    edit(patch)
    sheet(null)
    toast(mode === 'clip' ? 'Clip saved' : 'Note saved')
  }
  return (
    <>
      <h2>
        {note || clip ? 'Edit' : 'New'} {mode}
      </h2>
      <p>{e.title}</p>
      {mode === 'clip' ? (
        <>
          <input value={value} placeholder="Clip title" onChange={(e) => set(e.target.value)} />
          <div className="flex">
            <label>
              From (seconds)
              <input
                type="number"
                min="0"
                step="0.001"
                inputMode="decimal"
                value={a}
                onChange={(e) => A(e.target.value)}
              />
            </label>
            <label>
              To (seconds)
              <input
                type="number"
                min="0"
                step="0.001"
                inputMode="decimal"
                value={b}
                onChange={(e) => B(e.target.value)}
              />
            </label>
          </div>
          <textarea
            rows={3}
            value={memo}
            onChange={(e) => setMemo(e.target.value)}
            placeholder="Add a note (optional)"
          />
        </>
      ) : (
        <textarea
          rows={6}
          autoFocus
          placeholder="Your note…"
          value={value}
          onChange={(e) => set(e.target.value)}
        />
      )}
      <button className="primary" onClick={submit}>
        Save {mode}
      </button>
    </>
  )
}
export function addToList(l: List, items: Item[]) {
  const members = [...l.members]
  for (const item of items) if (!members.some((i) => itemKey(i) === itemKey(item))) members.push(item)
  edit({ ['list:' + l.id]: { ...l, members, modified_ms: Date.now() } })
}
export function Lists({ items }: { items: Item[] }) {
  const sheet = useSheet()
  function add(l: List) {
    addToList(l, items)
    toast('Added to ' + l.name)
    sheet(null)
  }
  return (
    <>
      <h2>Add to list</h2>
      {all<List>('list').map((l) => (
        <button className="action" key={l.id} onClick={() => add(l)}>
          {l.name}
        </button>
      ))}
      <button
        className="primary"
        onClick={() => {
          const name = prompt('List name')?.trim()
          if (name) add({ id: uid(), name, members: [], modified_ms: Date.now() })
        }}
      >
        New list
      </button>
    </>
  )
}
export function deleteItems(items: Item[]) {
  const patch: Record<string, unknown> = {}
  for (const i of items) {
    if (i.kind === 'episode') patch['star:' + episodeId(i.id)] = null
    else if (i.kind === 'show') patch['fav:' + i.id] = null
    else patch[itemKey(i)] = null
    if (i.kind === 'clip') {
      for (const n of all<Note>('note'))
        if (itemKey(n.target) === itemKey(i)) patch['note:' + n.id] = null
      remove(itemKey(i))
    }
  }
  for (const l of all<List>('list')) {
    const members = l.members.filter(
      (i) => !items.some((t) => itemKey(i) === itemKey(t)) && patch[itemKey(i)] !== null,
    )
    if (members.length !== l.members.length)
      patch['list:' + l.id] = { ...l, members, modified_ms: Date.now() }
  }
  state.prefs.imports = state.prefs.imports.filter(
    (i) => patch[itemKey(i)] !== null && !items.some((j) => itemKey(j) === itemKey(i)),
  )
  save('prefs')
  edit(patch)
}
export function Options({ entry: e, context }: { entry: Entry; context?: Show }) {
  const sheet = useSheet(),
    ep = e.episode,
    s = context || entryShow(e)
  const input = useRef<HTMLInputElement>(null)
  const act = (fn: () => void) => () => {
    fn()
    sheet(null)
  }
  const item: Item | undefined = e.clip
    ? { kind: 'clip', id: e.clip.id }
    : ep
      ? { kind: 'episode', id: keyOf(ep) }
      : undefined
  return (
    <>
      <h2>{e.title}</h2>
      <small>{e.artist}</small>
      <button className="action" onClick={act(() => enqueue([e], true))}>
        <ListPlus />
        Play next
      </button>
      <button className="action" onClick={act(() => enqueue([e]))}>
        <ListPlus />
        Add to queue
      </button>
      {ep && s && !e.clip && (
        <>
          <button className="action" onClick={act(() => star(ep, s))}>
            <Star />
            {get('star:' + episodeId(ep)) ? 'Unstar' : 'Star'} episode
          </button>
          <button
            className="action"
            onClick={act(() =>
              edit({
                ['progress:' + ep.audio_url]: { seconds: 0, played: !progress(ep.audio_url).played },
              }),
            )}
          >
            <Check />
            Mark {progress(ep.audio_url).played ? 'unplayed' : 'played'}
          </button>
          <button className="action" onClick={act(() => playQueue([e], 0, 0))}>
            <TimerReset />
            Play from start
          </button>
        </>
      )}
      {ep && (
        <>
          <button className="action" onClick={() => sheet(<Editor entry={e} context={s} mode="note" />)}>
            <NotebookPen />
            Add note
          </button>
          <button className="action" onClick={() => sheet(<Editor entry={e} context={s} mode="clip" />)}>
            <Scissors />
            {e.clip ? 'Edit clip' : 'New clip'}
          </button>
          <button
            className="action"
            onClick={() => {
              if (s) edit(source(s, ep))
              sheet(<Lists items={[item!]} />)
            }}
          >
            <FolderPlus />
            Add to saved list
          </button>
          {!e.clip && (
            <button className="action" onClick={() => input.current?.click()}>
              <FileUp />
              Import audio from Files
            </button>
          )}
          <input
            ref={input}
            type="file"
            hidden
            accept="audio/*"
            onChange={(event) => {
              const f = event.target.files?.[0]
              if (f)
                storeFile(e, new Response(f))
                  .then(() => {
                    cancel(e.id)
                    sheet(null)
                    toast('Available offline')
                  })
                  .catch(toast)
            }}
          />
        </>
      )}
      {e.clip && (
        <>
          <button className="action" onClick={act(() => exportClip(e).catch(toast))}>
            <ArrowDownToLine />
            Export MP3
          </button>
          <button
            className="action danger"
            onClick={act(() => {
              if (confirm('Delete clip and its notes?')) deleteItems([item!])
            })}
          >
            <Trash2 />
            Delete clip
          </button>
        </>
      )}
      <div className="flex">
        <span>{state.downloads[e.id] ? 'Available offline' : 'Download audio'}</span>
        <DownloadButton entry={e} />
      </div>
    </>
  )
}
