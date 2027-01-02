import { useRef, useState } from 'react'
import {
  Bookmark,
  Check,
  ChevronDown,
  ChevronRight,
  FileDown,
  FilePlus2,
  FileUp,
  FolderPlus,
  List,
  MoreHorizontal,
  NotebookPen,
  Scissors,
  Star,
  Trash2,
} from 'lucide-react'
import {
  all,
  edit,
  episodeEntry,
  findEpisode,
  get,
  itemKey,
  navigate,
  save,
  show,
  state,
  toast,
  uid,
  type Item,
  type Clip,
  type Entry,
  type List as SavedList,
  type Note,
  type Target,
} from './data'
import {
  addToList,
  amount,
  favorite,
  Art,
  Editor,
  Filter,
  Hero,
  Lists,
  Row,
  Tabs,
  deleteItems,
  time,
  useHoldDrag,
  useSheet,
  type DropHit,
} from './common'
import {
  savedItems,
  collectionFile,
  reviewFile,
  saveJson,
  favoritesFile,
  unique,
} from './transfer'
import { ReviewChanges } from './review'

function resolve(target: Target): Entry | undefined {
  const clip = target.kind === 'clip' ? get<Clip>('clip:' + target.id) : undefined
  const key = target.kind === 'episode' ? target.id : clip?.episode
  const e = key && findEpisode(key)
  if (e) return episodeEntry(e, show(e.feed_url), clip)
}
export function Transfer({
  favorites = false,
  items = [],
  lists = [],
  primary,
}: {
  favorites?: boolean
  items?: Item[]
  lists?: SavedList[]
  primary?: string
}) {
  const file = useRef<HTMLInputElement>(null),
    append = useRef(false),
    sheet = useSheet()
  const bundle = () => collectionFile(items, lists, primary)
  const pick = (isAppend: boolean) => {
    append.current = isAppend
    file.current?.click()
  }
  return (
    <>
      <input
        ref={file}
        type="file"
        hidden
        accept=".json,application/json"
        onChange={async (event) => {
          const f = event.target.files?.[0]
          event.target.value = ''
          if (!f) return
          try {
            const json = await f.text()
            const plan = reviewFile(json, append.current ? bundle() : undefined)
            sheet(<ReviewChanges title={append.current ? 'Append to JSON' : 'Import JSON'}
              source="file" {...plan} />)
          } catch (err) {
            toast(err)
          }
        }}
      />
      <button
        className="action"
        onClick={() => {
          try {
            saveJson(
              favorites ? favoritesFile() : bundle(),
              favorites ? 'soundkeep-favorites' : 'soundkeep-podcasts',
            )
          } catch (err) {
            toast(err)
          }
        }}
      >
        <FileDown />
        Export {favorites ? 'favorites' : 'JSON'}
      </button>
      {!favorites && (
        <button className="action" onClick={() => pick(true)}>
          <FilePlus2 />
          Append to JSON and save a copy
        </button>
      )}
      <button className="action" onClick={() => pick(false)}>
        <FileUp />
        Import {favorites ? 'favorites' : 'JSON'}
      </button>
    </>
  )
}
export function Saved() {
  const [tab, T] = useState('All'),
    [q, Q] = useState(''),
    [select, S] = useState(false),
    [picks, P] = useState<Item[]>([])
  const sheet = useSheet(),
    lists = all<SavedList>('list')
  const items = savedItems()
  const dragged = useRef(false)
  function change(tab: string) {
    T(tab)
    S(false)
    P([])
    Q('')
  }
  function updateList(l: SavedList, members: Item[], name = l.name) {
    edit({ ['list:' + l.id]: { ...l, name, members, modified_ms: Date.now() } })
    sheet(null)
  }
  function listMenu(l: SavedList) {
    sheet(
      <>
        <h2>{l.name}</h2>
        <button
          className="action"
          onClick={() => {
            const name = prompt('Rename list', l.name)?.trim()
            if (name) updateList(l, l.members, name)
          }}
        >
          Rename list
        </button>
        <Transfer items={l.members} lists={[l]} primary={l.id} />
        <button
          className="action danger"
          onClick={() => {
            if (confirm('Delete list and keep its items?')) {
              edit({ ['list:' + l.id]: null })
              sheet(null)
            }
          }}
        >
          <Trash2 />
          Delete list
        </button>
      </>,
    )
  }
  const textOf = (i: Item) =>
    i.kind === 'show'
      ? show(i.id)?.title
      : i.kind === 'note'
        ? get<Note>(itemKey(i))?.text
        : resolve(i)?.title
  const matchesQuery = (i: Item) => !q || !!textOf(i)?.toLocaleLowerCase().includes(q.toLocaleLowerCase())
  const result = items.filter((i) => {
    if (tab !== 'All' && tab !== 'Shows' && tab.toLowerCase() !== i.kind + 's') return false
    if (tab === 'Shows' && i.kind !== 'show') return false
    return matchesQuery(i)
  })
  const chosen = picks.filter((i) => result.some((j) => itemKey(i) === itemKey(j)) || tab === 'Shows')
  const listed = new Set(
    lists.flatMap((l) => l.members.filter((i) => i.kind === 'show').map((i) => i.id)),
  )
  const showItems = (rows: Item[]) =>
    unique(rows.filter((i) => i.kind === 'show' && matchesQuery(i)))
  function dropShows(ids: string[], hit: DropHit | null) {
    dragged.current = true
    const moving = unique(
      ids
        .map((id) => items.find((i) => itemKey(i) === id) || (id.startsWith('show:') ? { kind: 'show' as const, id: id.slice(5) } : null))
        .filter((i): i is Item => !!i && i.kind === 'show'),
    )
    if (!moving.length || !hit) return
    if (hit.kind === 'list') {
      const list = lists.find((l) => l.id === hit.id)
      if (list) {
        addToList(list, moving)
        toast('Added to ' + list.name)
      }
      return
    }
    if (hit.kind !== 'show') return
    const owner = lists.find((l) => l.members.some((m) => m.kind === 'show' && m.id === hit.id))
    if (owner) {
      addToList(owner, moving)
      toast('Added to ' + owner.name)
      return
    }
    if (moving.every((i) => i.id === hit.id)) return
    const name = prompt('List name')?.trim()
    if (!name) return
    const id = uid()
    edit({
      ['list:' + id]: {
        id,
        name,
        members: unique([...moving, { kind: 'show', id: hit.id }]),
        modified_ms: Date.now(),
      },
    })
    toast('Created ' + name)
  }
  const over = useHoldDrag(
    tab === 'Shows' && !select,
    dropShows,
    chosen.filter((i) => i.kind === 'show').map(itemKey),
  )
  const more = () =>
    sheet(
      <>
        <h2>{chosen.length ? chosen.length + ' selected' : 'Saved collection'}</h2>
        <Transfer items={chosen.length ? chosen : items} lists={chosen.length ? [] : lists} />
      </>,
    )
  function renderItem(i: Item, list?: SavedList) {
    const k = itemKey(i),
      checked = chosen.some((j) => itemKey(j) === k)
    const pick = () => P(checked ? picks.filter((j) => itemKey(j) !== k) : [...picks, i])
    const openShow = () => {
      if (dragged.current) {
        dragged.current = false
        return
      }
      if (i.kind === 'show') navigate('Podcasts', i.id)
    }
    if (i.kind === 'show') {
      const s = show(i.id)
      return s ? (
        <div
          className={'row hold' + (over === 'show:' + i.id ? ' dropok' : '')}
          key={k + (list?.id || '')}
          data-hold={k}
          data-drop="show"
          data-drop-id={i.id}
        >
          <button className="rowbody" onClick={select ? pick : openShow}>
            <Art src={s.image_url} title={s.title} />
            <span className="copy">
              <strong>{s.title}</strong>
              <small>{s.author || 'Podcast'}</small>
            </span>
          </button>
          {select ? (
            checked && <Check />
          ) : (
            <button
              aria-label="Show options"
              onClick={() =>
                sheet(
                  <>
                    <h2>{s.title}</h2>
                    <button className="action" onClick={() => sheet(<Lists items={[i]} />)}>
                      <FolderPlus />
                      Add to list
                    </button>
                    {list && (
                      <button
                        className="action"
                        onClick={() => {
                          updateList(
                            list,
                            list.members.filter((m) => itemKey(m) !== k),
                          )
                        }}
                      >
                        Remove from list
                      </button>
                    )}
                    <button
                      className="action"
                      onClick={() => {
                        favorite(s)
                        sheet(null)
                      }}
                    >
                      <Star />
                      {get('fav:' + i.id) ? 'Unfavorite' : 'Favorite'}
                    </button>
                  </>,
                )
              }
            >
              <MoreHorizontal />
            </button>
          )}
        </div>
      ) : null
    }
    if (i.kind === 'note') {
      const note = get<Note>(k)
      if (!note) return null
      const e = resolve(note.target)
      const open = () => {
        if (e) sheet(<Editor entry={e} mode="note" note={note} />)
        else toast('Episode unavailable, sync to retry.')
      }
      return (
        <div key={k} className="row">
          <button className="rowbody" onClick={select ? pick : open}>
            <NotebookPen />
            <span className="copy">
              <strong>{note.text}</strong>
              <small>{e?.title || 'Saved note'}</small>
            </span>
          </button>
          {select ? (
            checked && <Check />
          ) : (
            <button
              aria-label="Note options"
              onClick={() =>
                sheet(
                  <>
                    <h2>Note</h2>
                    <p className="note">{note.text}</p>
                    <button className="action" onClick={open}>
                      <NotebookPen />
                      Edit note
                    </button>
                    <button className="action" onClick={() => sheet(<Lists items={[i]} />)}>
                      <FolderPlus />
                      Add to list
                    </button>
                    <button
                      className="action danger"
                      onClick={() => {
                        if (confirm('Delete note?')) {
                          deleteItems([i])
                          sheet(null)
                        }
                      }}
                    >
                      <Trash2 />
                      Delete note
                    </button>
                  </>,
                )
              }
            >
              <MoreHorizontal />
            </button>
          )}
        </div>
      )
    }
    const e = resolve(i)
    return e ? (
      <Row
        key={k}
        entry={e}
        extra={e.clip ? 'Clip · ' + time(e.clip.range.start_ms / 1000) : undefined}
        select={select ? pick : undefined}
        checked={checked}
      />
    ) : null
  }
  return (
    <>
      <Hero
        title="Saved"
        info={amount(items.length, 'item') + ' · ' + amount(lists.length, 'list')}
        icon={<Bookmark />}
      />
      <Tabs items={['All', 'Shows', 'Episodes', 'Clips', 'Notes']} value={tab} change={change} />
      <Filter value={q} onChange={Q} placeholder="Search saved items" />
      <div className="flex">
        <h2>{tab === 'Shows' ? amount(lists.length, 'list') : amount(result.length, 'item')}</h2>
        <button
          className="accent right"
          onClick={() => {
            S(!select)
            P([])
          }}
        >
          {select ? 'Done' : 'Select'}
        </button>
        <button aria-label="Import and export" onClick={more}>
          <MoreHorizontal />
        </button>
      </div>
      {select && (
        <div className="flex sticky">
          <button onClick={() => P(chosen.length ? [] : result)}>
            {chosen.length ? 'Clear' : 'Select all'}
          </button>
          <button
            className="sub"
            disabled={!chosen.length}
            onClick={() => sheet(<Lists items={chosen} />)}
          >
            <FolderPlus size={18} />
            Add {chosen.length}
          </button>
        </div>
      )}
      {tab === 'Shows' ? (
        <>
          <button
            className="action accent"
            onClick={() => {
              const name = prompt('List name')?.trim()
              if (name) {
                const id = uid()
                edit({ ['list:' + id]: { name, id, members: [], modified_ms: Date.now() } })
              }
            }}
          >
            <FolderPlus />
            New list
          </button>
          {lists.map((l) => {
            const members = q ? l.members.filter(matchesQuery) : l.members
            if (q && !members.length && !l.name.toLocaleLowerCase().includes(q.toLocaleLowerCase()))
              return null
            const closed = !!state.prefs.collapsed[l.id]
            return (
              <section key={l.id}>
                <div
                  className={'flex hold' + (over === 'list:' + l.id ? ' dropok' : '')}
                  data-drop="list"
                  data-drop-id={l.id}
                >
                  <button
                    className="title"
                    onClick={() => {
                      state.prefs.collapsed[l.id] = !closed
                      save('prefs')
                    }}
                  >
                    {closed ? <ChevronRight /> : <ChevronDown />}
                    {l.name} · {l.members.length}
                  </button>
                  <button aria-label={'Options for ' + l.name} onClick={() => listMenu(l)}>
                    <MoreHorizontal />
                  </button>
                </div>
                {!closed && members.map((i) => renderItem(i, l))}
                {!closed && !l.members.length && <p>Empty list. Drop a show here or use Select.</p>}
              </section>
            )
          })}
          <h2>Unlisted shows</h2>
          {showItems(items.filter((i) => i.kind === 'show' && !listed.has(i.id))).map((i) =>
            renderItem(i),
          )}
          {!lists.length && !items.some((i) => i.kind === 'show') && (
            <div className="empty">
              <List />
              <h3>Group your shows</h3>
              <p>Create a list, then drop a show onto it or use Select → Add to list.</p>
            </div>
          )}
        </>
      ) : (
        <>
          {result.map((i) => renderItem(i))}
          {!result.length && (
            <div className="empty">
              <Scissors />
              <h3>{q ? 'No matches' : 'Keep a moment'}</h3>
              <p>
                {q
                  ? 'Try another search.'
                  : 'Star an episode, mark a clip or write a note while you listen.'}
              </p>
            </div>
          )}
        </>
      )}
    </>
  )
}
