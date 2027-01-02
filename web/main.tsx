import { createRoot } from 'react-dom/client'
import {
  cloneElement,
  isValidElement,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type ReactNode,
} from 'react'
import {
  ArrowDownToLine,
  Bookmark,
  ChevronDown,
  Ellipsis,
  Headphones,
  LibraryBig,
  ListMusic,
  NotebookPen,
  Pause,
  Play,
  Repeat,
  Repeat1,
  RotateCcw,
  RotateCw,
  Scissors,
  Settings2,
  Shuffle,
  SkipBack,
  SkipForward,
  X,
} from 'lucide-react'
import { state, init, version, save, useStore, themes, navigate, notify, toast } from './data'
import { Art, DownloadButton, Editor, Options, Sheets, time, useSheet } from './common'
import { Podcasts, Library, Queue } from './browse'
import { cleanInterrupted, retry } from './downloads'
import { monitorPodcast } from './podcasts'
import {
  usePlayhead,
  current,
  restore,
  player,
  seek,
  skip,
  step,
  toggle,
  toggleShuffle,
  statusText,
  retryPlayback,
} from './player'
import { InstallHelp, Badge, Release, Settings } from './settings'
import { Saved } from './saved'
import './style.css'

function Player({ expand }: { expand: () => void }) {
  usePlayhead()
  const e = current()
  if (!e) return null
  return (
    <div className="mini">
      <button className="rowbody" aria-label="Open now playing" onClick={expand}>
        <Art src={e.art} title={e.title} />
        <span className="copy">
          <strong>{e.title}</strong>
          <small>{statusText() || e.artist}</small>
        </span>
      </button>
      <button
        aria-label={player.playing ? 'Pause' : player.interrupted || player.failed ? 'Resume' : 'Play'}
        className="round play"
        onClick={player.failed ? retryPlayback : toggle}
      >
        {player.playing ? <Pause /> : <Play />}
      </button>
      <button aria-label="Next" onClick={() => step(1)}>
        <SkipForward />
      </button>
      <i
        className="progress"
        style={{ width: Math.min(100, (100 * player.time) / (player.duration || 1)) + '%' }}
      />
    </div>
  )
}
function NowPlaying({ close }: { close: () => void }) {
  usePlayhead()
  const e = current(),
    sheet = useSheet(),
    p = state.prefs
  if (!e) return null
  const mark = () => {
    if (player.mark === null) {
      player.mark = player.time
      notify()
      return
    }
    if (player.mark >= player.time) return toast('Play or seek past the start of the clip.')
    sheet(
      <Editor
        entry={e}
        mode="clip"
        start={Math.round(player.mark * 1000) / 1000}
        end={Math.round(player.time * 1000) / 1000}
      />,
    )
    player.mark = null
    notify()
  }
  return (
    <div className="full" role="dialog" aria-label="Now playing">
      <div className="player">
        <div className="flex">
          <button onClick={close} aria-label="Minimize player">
            <ChevronDown />
          </button>
          <small>NOW PLAYING</small>
          <button onClick={() => sheet(<Options entry={e} />)} aria-label="Playback options">
            <Ellipsis />
          </button>
        </div>
        <div className="sleeve">
          <Art src={e.art} title={e.title} />
        </div>
        <div className="flex">
          <div className="copy">
            <h2>{e.title}</h2>
            <p>{e.artist}</p>
          </div>
          <DownloadButton entry={e} />
        </div>
        <div className="scrub">
          <input
            type="range"
            aria-label="Seek"
            min="0"
            max={player.duration || 1}
            step="0.1"
            disabled={!player.duration}
            value={Math.min(player.time, player.duration || 0)}
            onChange={(event) => seek(Number(event.target.value))}
          />
          <div className="flex">
            <small>{time(player.time)}</small>
            <small>{statusText() || time(player.duration)}</small>
          </div>
        </div>
        <div className="transport">
          <button aria-label="Previous" onClick={() => step(-1)}>
            <SkipBack />
          </button>
          <button aria-label={'Back ' + p.back + ' seconds'} onClick={() => skip(-p.back)}>
            <RotateCcw />
            <b>{p.back}</b>
          </button>
          <button
            aria-label={player.playing ? 'Pause' : 'Play'}
            onClick={player.failed ? retryPlayback : toggle}
            className="round play big"
          >
            {player.playing ? <Pause /> : <Play />}
          </button>
          <button aria-label={'Forward ' + p.forward + ' seconds'} onClick={() => skip(p.forward)}>
            <RotateCw />
            <b>{p.forward}</b>
          </button>
          <button aria-label="Next track" onClick={() => step(1)}>
            <SkipForward />
          </button>
        </div>
        <div className="flex secondary">
          <button aria-label="Shuffle" aria-pressed={p.shuffle} onClick={toggleShuffle}>
            <Shuffle />
          </button>
          {e.episode && !e.clip && (
            <button aria-pressed={player.mark !== null} onClick={mark}>
              <Scissors />
              {player.mark === null ? 'Clip' : 'End clip'}
            </button>
          )}
          {e.episode && (
            <button aria-label="Add note" onClick={() => sheet(<Editor entry={e} mode="note" />)}>
              <NotebookPen />
            </button>
          )}
          <button aria-label="View queue" onClick={() => sheet(<Queue />)}>
            <ListMusic />
          </button>
          <button
            aria-label={['Repeat off', 'Repeat all', 'Repeat one'][p.repeat]}
            aria-pressed={p.repeat > 0}
            onClick={() => {
              p.repeat = (p.repeat + 1) % 3
              save('prefs')
            }}
          >
            {p.repeat === 2 ? <Repeat1 /> : <Repeat />}
          </button>
        </div>
        {(player.interrupted || player.failed) && (
          <button className="primary" onClick={retryPlayback}>
            {player.failed ? 'Retry playback' : 'Resume playback'}
          </button>
        )}
        {player.mark !== null && (
          <button
            className="sub"
            onClick={() => {
              player.mark = null
              notify()
            }}
          >
            Cancel clip from {time(player.mark)}
          </button>
        )}
      </div>
    </div>
  )
}
const tabs = [
  ['Library', LibraryBig],
  ['Podcasts', Headphones],
  ['Saved', Bookmark],
  ['Settings', Settings2],
] as const
function App() {
  useStore()
  const [content, sheet] = useState<ReactNode>(null),
    [expanded, E] = useState(false)
  const modal = useRef<HTMLDialogElement>(null)
  const p = state.prefs,
    theme = themes[p.theme]
  const full = expanded && !!current()
  useLayoutEffect(() => {
    const root = document.documentElement
    root.style.setProperty('--wordmark', 'url("/logo.png")')
    for (const [k, v] of Object.entries(theme.colors)) root.style.setProperty('--' + k, v)
    root.style.colorScheme = theme.dark ? 'dark' : 'light'
    document.querySelector('meta[name=theme-color]')!.setAttribute('content', theme.colors.background)
  }, [theme])
  useEffect(() => {
    if (content) {
      modal.current?.showModal()
      if (modal.current) modal.current.scrollTop = 0
    } else modal.current?.close()
    const escape = (event: KeyboardEvent) => {
      if (event.key === 'Escape' && !content) E(false)
    }
    window.addEventListener('keydown', escape)
    return () => window.removeEventListener('keydown', escape)
  }, [content, full])
  const update = state.update
  const installing =
    /iPhone|iPad/.test(navigator.userAgent) &&
    !window.matchMedia('(display-mode: standalone)').matches &&
    !(navigator as Navigator & { standalone?: boolean }).standalone
  return (
    <Sheets.Provider value={sheet}>
      <header>
        <div className="brandbar">
          <div role="img" aria-label="Soundkeep" className="brand" />
          <button className="version" onClick={() => sheet(<Release />)}>
            v{version}
          </button>
          <Badge />
        </div>
        {update && (
          <button onClick={() => sheet(<Release />)} className="update">
            <ArrowDownToLine size={16} />
            Update available · {update.version}
          </button>
        )}
      </header>
      <main key={p.tab}>
        {installing && (
          <div className="installhelp">
            <button className="sub wide" onClick={() => sheet(<InstallHelp />)}>
              Install on your Home Screen
            </button>
          </div>
        )}
        {p.tab === 'Library' ? (
          <Library />
        ) : p.tab === 'Settings' ? (
          <Settings />
        ) : p.tab === 'Saved' ? (
          <Saved />
        ) : (
          <Podcasts />
        )}
      </main>
      <footer>
        <div className="dock">
          <Player expand={() => E(true)} />
          <nav>
            {tabs.map(([name, Icon]) => (
              <button
                key={name}
                aria-current={p.tab === name ? 'page' : undefined}
                onClick={() => {
                  if (p.tab === name && name === 'Podcasts' && p.selected) {
                    navigate(name, '')
                    window.dispatchEvent(new Event('podcasts-home'))
                  } else navigate(name)
                }}
              >
                <Icon />
                {name}
              </button>
            ))}
          </nav>
        </div>
      </footer>
      {full && <NowPlaying close={() => E(false)} />}
      <dialog
        ref={modal}
        aria-label="Soundkeep actions"
        onCancel={() => sheet(null)}
        onClick={(e) => {
          if (e.target === modal.current) sheet(null)
        }}
      >
        <div className="sheet">
          <button className="close" aria-label="Close" onClick={() => sheet(null)}>
            <X size={19} />
          </button>
          {isValidElement(content) ? cloneElement(content) : content}
        </div>
        {content && state.message && (
          <div role="status" className="toast">
            {state.message}
          </div>
        )}
      </dialog>
      {!content && state.message && (
        <div role="status" className="toast">
          {state.message}
        </div>
      )}
    </Sheets.Provider>
  )
}
const root = createRoot(document.getElementById('root')!)
init()
  .then(() => {
    monitorPodcast()
    restore()
    cleanInterrupted().catch(toast)
    retry()
    root.render(<App />)
  })
  .catch(() =>
    root.render(
      <main className="empty">
        <h2>Cannot open local storage</h2>
        <p>Check available storage and reopen Soundkeep in a regular Safari window.</p>
        <button onClick={() => location.reload()}>Retry</button>
      </main>,
    ),
  )
