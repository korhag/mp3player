import { useRef, useState } from 'react'
import {
  Bookmark,
  Check,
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
  show,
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
  useSheet,
} from './common'
import { savedItems, collectionFile, importFile, saveJson, appendFile, favoritesFile } from './transfer'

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
            if (append.current) saveJson(appendFile(json, bundle()), 'soundkeep-merged')
            else importFile(json)
            sheet(null)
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
    [listId, L] = useState(''),
    [select, S] = useState(false),
    [picks, P] = useState<Item[]>([])
  const sheet = useSheet(),
    lists = all<SavedList>('list'),
    list = lists.find((l) => l.id === listId)
  const items = savedItems()
  function change(tab: string, id = '') {
    T(tab)
    L(id)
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
              change('Lists')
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
  const result = (list?.members || items).filter((i) => {
    if (!list && tab !== 'All' && tab.toLowerCase() !== i.kind + 's') return false
    if (!q) return true
    const text =
      i.kind === 'show'
        ? show(i.id)?.title
        : i.kind === 'note'
          ? get<Note>(itemKey(i))?.text
          : resolve(i)?.title
    return text?.toLocaleLowerCase().includes(q.toLocaleLowerCase())
  })
  const chosen = picks.filter((i) => result.some((j) => itemKey(i) === itemKey(j)))
  const more = () =>
    sheet(
      <>
        <h2>{chosen.length ? chosen.length + ' selected' : 'Saved collection'}</h2>
        <Transfer items={chosen.length ? chosen : items} lists={chosen.length ? [] : lists} />
      </>,
    )
  return (
    <>
      <Hero
        title="Saved"
        info={amount(items.length, 'item') + ' · ' + amount(lists.length, 'list')}
        icon={<Bookmark />}
      />
      <Tabs
        items={['All', 'Shows', 'Episodes', 'Clips', 'Notes', 'Lists']}
        value={tab}
        change={change}
      />
      {tab === 'Lists' && !list ? (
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
          {lists.map((l) => (
            <div className="row" key={l.id}>
              <button className="rowbody" onClick={() => change('Lists', l.id)}>
                <List />
                {l.name} · {l.members.length}
              </button>
              <button aria-label={'Options for ' + l.name} onClick={() => listMenu(l)}>
                <MoreHorizontal />
              </button>
            </div>
          ))}
        </>
      ) : (
        <>
          {list && (
            <div className="flex">
              <button className="title" onClick={() => change('Lists')}>
                Lists <ChevronRight />
                {list.name}
              </button>
              <button onClick={() => listMenu(list)} aria-label="List options">
                <MoreHorizontal />
              </button>
            </div>
          )}
          <Filter value={q} onChange={Q} placeholder="Search saved items" />
          <div className="flex">
            <h2>{amount(result.length, 'item')}</h2>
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
              {list && (
                <button
                  disabled={!chosen.length}
                  onClick={() => {
                    updateList(
                      list,
                      list.members.filter((i) => !chosen.includes(i)),
                    )
                    P([])
                  }}
                >
                  Remove
                </button>
              )}
            </div>
          )}
          {result.map((i) => {
            const k = itemKey(i),
              checked = chosen.some((j) => itemKey(j) === k)
            const pick = () => P(checked ? picks.filter((j) => itemKey(j) !== k) : [...picks, i])
            if (i.kind === 'show') {
              const s = show(i.id)
              return s ? (
                <div className="row" key={k}>
                  <button className="rowbody" onClick={select ? pick : () => navigate('Podcasts', i.id)}>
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
          })}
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
