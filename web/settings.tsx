import { useEffect, useState } from 'react'
import {
  Activity,
  ArrowDownToLine,
  ChevronRight,
  Check,
  CloudOff,
  Database,
  HardDrive,
  KeyRound,
  LoaderCircle,
  Palette,
  Radio,
  RefreshCw,
  Server,
  Settings2,
  Share,
  WifiOff,
} from 'lucide-react'
import {
  build,
  check,
  automatic,
  closeReview,
  confirmSync,
  restoreBackup,
  reviewSync,
  count,
  useStore,
  flush,
  navigate,
  save,
  state,
  themes,
  toast,
  version,
  worker,
} from './data'
import { bytes, Hero, useSheet } from './common'
import { verifyPodcast, forgetPodcast } from './podcasts'
import { Transfer } from './saved'
import { checkpoint } from './player'
import { usePlaybackEvents } from './playbackEvents'
import { ReviewChanges } from './review'
import type { Direction } from './sync'

export function Badge() {
  const { checked, connected, checking } = state
  const label = !navigator.onLine
    ? 'Device offline'
    : !checked
      ? 'Checking server'
      : connected
        ? 'Server connected'
        : 'Server unavailable'
  const Icon = !navigator.onLine ? WifiOff : !checked ? LoaderCircle : connected ? Server : CloudOff
  const sheet = useSheet()
  return (
    <button
      className={'badge ' + (connected ? 'connected' : '')}
      onClick={() => sheet(<Connection />)}
      aria-label={label}
      title={label}
    >
      <Icon size={14} className={checking && !checked ? 'spin' : ''} />
      {label}
      {!!count() && <b>{count()}</b>}
      {(state.syncError || !!state.reviewCount) && <b>!</b>}
    </button>
  )
}
function Connection() {
  const sheet = useSheet()
  const start = async (mode: Direction) => {
    try {
      const review = await reviewSync(mode)
      sheet(<ReviewChanges
        title={{ sync: 'Sync with Server', import: 'Import from Server', export: 'Export to Server' }[mode]}
        preview={review.preview}
        detail={review.reconnect ? 'The server library changed. Applying this full comparison will reconnect this device.' :
          mode === 'sync' ? 'Only metadata moves between this device and the server.' :
          (mode === 'import' ? 'Merge all podcast metadata into this device.' : 'Merge all podcast metadata into the server.') +
          (state.automatic ? ' Automatic two-way sync resumes afterward.' : '')}
        apply={(choices) => confirmSync(review, choices)}
        close={closeReview}
      />)
    } catch (err) {
      toast(err)
    }
  }
  return (
    <>
      <h2>Private server</h2>
      <p>
        {state.connected
          ? 'Connected to ' + location.host + '.'
          : 'Connect to Tailscale for music streaming, sync and updates. Downloaded tracks are always available on this device.'}
      </p>
      <div className="flex">
        <span>Last sync</span>
        <small>{state.lastSync ? new Date(state.lastSync).toLocaleString() : 'Never'}</small>
      </div>
      <div className="flex">
        <span>Pending changes</span>
        <b>{count()}</b>
      </div>
      {state.reviewCount > 0 && <p className="accent">{state.reviewCount} pending review</p>}
      {(state.syncPhase || state.syncOutcome) && <p role="status">{state.syncPhase || state.syncOutcome}</p>}
      {state.syncError && (
        <p role="alert" className="danger">
          {state.syncError}
        </p>
      )}
      <button className="primary wide" disabled={state.checking} onClick={() => start('sync')}>
        <RefreshCw className={state.checking ? 'spin' : ''} size={16} />
        Sync Now
      </button>
      <button className="action" role="switch" aria-checked={state.automatic}
        disabled={state.checking} onClick={() => automatic(!state.automatic).catch(toast)}>
        Automatic sync <span className="right accent">{state.automatic ? 'On' : 'Paused'}</span>
      </button>
      <details>
        <summary>Transfer or restore metadata</summary>
        <small>Entire podcast library. Audio and credentials stay on this device.</small>
        <button className="action" disabled={state.checking} onClick={() => start('export')}>
          Export to Server
        </button>
        <button className="action" disabled={state.checking} onClick={() => start('import')}>
          Import from Server
        </button>
        {state.backups.map((date) => (
          <button className="action" key={date} disabled={state.checking}
            onClick={() => {
              if (confirm('Restore this device’s metadata and pending edits from ' + new Date(date).toLocaleString() +
                '? Current metadata will be backed up first. Automatic sync will pause.'))
                restoreBackup(date).catch(toast)
            }}>
            Restore metadata <small className="right">{new Date(date).toLocaleString()}</small>
          </button>
        ))}
      </details>
      <div className="flex">
        <span>Offline setup</span>
        <small>{state.offlineReady ? 'Ready' : 'Connect and retry'}</small>
      </div>
    </>
  )
}
export function Release() {
  const [busy, B] = useState(false)
  async function apply(type: 'update' | 'rollback') {
    B(true)
    try {
      checkpoint()
      await flush()
      await worker(type)
      checkpoint()
      await flush()
      location.reload()
    } catch (err) {
      toast(err)
      B(false)
    }
  }
  return (
    <>
      <h2>Soundkeep {version}</h2>
      <small>
        Build {build} · {state.offlineReady ? 'Ready offline' : 'Setting up offline access'}
      </small>
      {state.update ? (
        <button className="primary" disabled={!state.connected || busy} onClick={() => apply('update')}>
          <ArrowDownToLine size={18} />
          {busy ? 'Installing…' : 'Install ' + state.update.version + ' and reopen'}
        </button>
      ) : (
        <p>{state.connected ? 'You’re up to date.' : 'Connect to your server to check for updates.'}</p>
      )}
      {state.previous && (
        <button
          className="action"
          disabled={busy}
          onClick={() => {
            if (confirm('Restore the previous app version and reopen?')) apply('rollback')
          }}
        >
          Restore previous version
        </button>
      )}
      <button className="action" disabled={state.checking} onClick={check}>
        Check for updates
      </button>
      <Connection />
    </>
  )
}
function PodcastStatus({ draft = false }: { draft?: boolean }) {
  const label = draft && state.podcastStatus === 'Connected' ? 'Not configured' : state.podcastStatus
  const connected = label === 'Connected'
  const green = themes[state.prefs.theme].dark ? '#5be194' : '#006938'
  return (
    <span
      role="status"
      style={{ display: 'inline-flex', alignItems: 'center', gap: 5, color: connected ? green : 'inherit' }}
    >
      {connected && <Check size={17} strokeWidth={3} aria-hidden="true" />}
      {label === 'Verifying' && <LoaderCircle size={16} className="spin" aria-hidden="true" />}
      {label}
    </span>
  )
}
function Pair() {
  useStore()
  const [code, C] = useState(''),
    [key, K] = useState(''),
    [secret, S] = useState(''),
    busy = state.podcastStatus === 'Verifying',
    draft = Boolean(code || key || secret)
  function clear() {
    K('')
    S('')
    C('')
  }
  async function connect(from: 'pair' | 'manual' | 'test') {
    const candidate = from === 'pair' ? code.trim() : from === 'manual'
      ? { apiKey: key.trim(), secret: secret.trim() } : undefined
    if (await verifyPodcast(candidate)) clear()
  }
  return (
    <>
      <h2>Podcast Index</h2>
      <PodcastStatus draft={draft} />
      {state.podcastDetail && <p>{state.podcastDetail}</p>}
      {draft && state.credentials && <p>Your saved credentials stay in place until a new pair passes verification.</p>}
      <p>
        On your computer, go to Settings → Server → Share Podcast Index credentials. Enter the code here
        within five minutes.
      </p>
      <input
        aria-label="Pairing code"
        type="password"
        disabled={busy}
        placeholder="8-digit pairing code"
        inputMode="numeric"
        maxLength={8}
        value={code}
        onChange={(e) => C(e.target.value.replace(/\D/g, ''))}
      />
      <button className="primary" disabled={busy || code.length !== 8} onClick={() => connect('pair')}>
        Pair with desktop
      </button>
      <details>
        <summary>Enter credentials manually</summary>
        <input
          type="password"
          disabled={busy}
          autoComplete="off"
          placeholder="API key"
          value={key}
          onChange={(e) => K(e.target.value)}
        />
        <input
          type="password"
          disabled={busy}
          autoComplete="off"
          placeholder="API secret"
          value={secret}
          onChange={(e) => S(e.target.value)}
        />
        <button className="sub" disabled={busy || !key.trim() || !secret.trim()} onClick={() => connect('manual')}>
          Save and check
        </button>
      </details>
      {state.credentials && (
        <>
          <button className="action" disabled={busy} onClick={() => connect('test')}>
            Check saved credentials
          </button>
          <button
            className="sub"
            disabled={busy}
            onClick={() => {
              if (confirm('Remove Podcast Index credentials from this device?')) {
                clear()
                void forgetPodcast()
              }
            }}
          >
            Forget credentials
          </button>
        </>
      )}
    </>
  )
}
function ThemePicker() {
  return (
    <>
      <h2>Choose a theme</h2>
      <div className="themes">
        {Object.entries(themes).map(([id, t]) => (
          <button
            key={id}
            className="action"
            aria-pressed={state.prefs.theme === id}
            onClick={() => {
              state.prefs.theme = id
              save('prefs')
            }}
          >
            <span className="swatches" style={{ background: t.colors.background }}>
              {['surface', 'text', 'accent'].map((k) => (
                <i key={k} style={{ background: t.colors[k] }} />
              ))}
            </span>
            {t.label}
            {state.prefs.theme === id && <Check size={17} className="right" />}
          </button>
        ))}
      </div>
    </>
  )
}
function PlaybackEvents() {
  const events = usePlaybackEvents()
  const lifecycle = ['launch', 'visible', 'hidden', 'pageshow', 'pagehide', 'audio-session', 'unsupported-control']
  const hasPlayback = events.some((e) => !lifecycle.includes(e.kind))
  const copy = async () => {
    try {
      const lines = events.map((e) => [new Date(e.t).toLocaleString(), e.kind, e.detail].join(' · '))
      await navigator.clipboard.writeText(lines.join('\n'))
      toast('Playback events copied.')
    } catch {
      toast('Could not copy. Select the events or take a screenshot.')
    }
  }
  return (
    <>
      <h2>Playback events</h2>
      {hasPlayback ? (
        <>
          <div className="flex">
            <small>Newest first · On this device</small>
            <button className="sub" onClick={copy}>
              Copy events
            </button>
          </div>
          <ol className="playbacklog">
            {events.slice().reverse().map((e, i) => (
              <li key={events.length - i}>
                <time>{new Date(e.t).toLocaleTimeString()}</time>
                <strong>{e.kind}</strong>
                <small>{e.detail}</small>
              </li>
            ))}
          </ol>
        </>
      ) : (
        <p>No playback events yet. Play an episode or a song to see events here.</p>
      )}
    </>
  )
}
function Storage() {
  const [estimate, E] = useState<StorageEstimate>({}),
    [persist, P] = useState(false)
  const sheet = useSheet()
  useEffect(() => {
    navigator.storage
      ?.estimate?.()
      .then(E)
      .catch(() => {})
    navigator.storage
      ?.persisted?.()
      .then(P)
      .catch(() => {})
  }, [])
  return (
    <>
      <h2>Offline storage</h2>
      <p>
        Downloaded audio uses {bytes(Object.values(state.downloads).reduce((n, d) => n + d.size, 0))}.
      </p>
      {estimate.quota && (
        <>
          <progress value={estimate.usage} max={estimate.quota} />
          <small>
            {bytes(estimate.usage || 0)} used of approximately {bytes(estimate.quota)}
          </small>
        </>
      )}
      <p>
        {persist
          ? 'Persistent storage enabled.'
          : 'Your browser may reclaim space when storage runs low.'}{' '}
        Keep Soundkeep open while downloading large files. Interrupted downloads retry when you come
        back.
      </p>
      <button className="action" onClick={() => sheet(<PlaybackEvents />)}>
        <Activity />
        Playback events
        <ChevronRight className="right" size={16} />
      </button>
      <button
        className="primary"
        onClick={() => {
          sheet(null)
          navigate('Library', 'Downloads')
        }}
      >
        Manage downloads
      </button>
    </>
  )
}
export function InstallHelp() {
  return (
    <>
      <h2>Install on iPhone</h2>
      <p>
        Open this address in Safari with Tailscale connected. Tap Share → Add to Home Screen and enable
        Open as Web App.
      </p>
      <img
        className="qr"
        src="/api/v1/install.png"
        alt="Scan this code with your iPhone"
        onError={(e) => (e.currentTarget.hidden = true)}
      />
      <button
        className="sub wide"
        onClick={() =>
          navigator.clipboard
            .writeText(location.origin + '/')
            .then(() => toast('Link copied'))
            .catch(toast)
        }
      >
        Copy installation link
      </button>
      <p>
        Open the Home Screen app with Tailscale connected. Wait for “Ready offline” and pair Podcast
        Index there.
      </p>
    </>
  )
}
export function Settings() {
  const sheet = useSheet()
  const p = state.prefs
  const opts = [5, 10, 15, 30, 45, 60, 90, 120]
  const button = (Icon: typeof Palette, title: string, value: string, action: () => void) => (
    <button className="action" onClick={action}>
      <Icon />
      {title}
      <small className="right">{value}</small>
      <ChevronRight size={16} />
    </button>
  )
  return (
    <>
      <Hero title="Settings" icon={<Settings2 />} info={'Soundkeep ' + version} />
      <section className="panel">
        {button(Palette, 'Theme', themes[p.theme].label, () => sheet(<ThemePicker />))}
        {(['back', 'forward'] as const).map((k) => (
          <label key={k} className="action">
            <Radio />
            Skip {k}
            <select
              value={p[k]}
              className="right"
              onChange={(e) => {
                p[k] = Number(e.target.value)
                save('prefs')
              }}
            >
              {opts.map((n) => (
                <option value={n} key={n}>
                  {n} s
                </option>
              ))}
            </select>
          </label>
        ))}
        {button(Activity, 'Playback events', '', () => sheet(<PlaybackEvents />))}
      </section>
      <section className="panel">
        <button className="action" onClick={() => sheet(<Pair />)}>
          <KeyRound />
          Podcast Index
          <small className="right"><PodcastStatus /></small>
          <ChevronRight size={16} />
        </button>
        {button(HardDrive, 'Downloads', Object.keys(state.downloads).length + ' files', () =>
          sheet(<Storage />),
        )}
        {button(Database, 'Favorites', 'Import or export', () =>
          sheet(
            <>
              <h2>Favorite shows</h2>
              <Transfer favorites />
            </>,
          ),
        )}
        {button(Share, 'Install on iPhone', '', () => sheet(<InstallHelp />))}
      </section>
      <section className="panel">
        <Release />
      </section>
    </>
  )
}
