import { useEffect, useState } from 'react'
import { state, toast } from './data'
import { useSheet } from './common'
import { summary, type Choices, type Summary } from './sync'

// The same choices apply to a private-server preview and a local JSON import.
export function ReviewChanges({
  title, preview, apply, detail, source = 'server', close,
}: {
  title: string
  preview: Summary
  apply: (decisions: Choices) => Promise<void>
  detail?: string
  source?: 'server' | 'file'
  close?: () => void
}) {
  const sheet = useSheet()
  const { conflicts, removals } = preview
  const [choices, setChoices] = useState<Choices>(() =>
    Object.fromEntries(conflicts.filter((c) => c.both).map((c) => [c.id, 'both'])))
  const [saving, setSaving] = useState(false)
  useEffect(() => close, [close])
  const allChosen = conflicts.every((c) => choices[c.id])
  return (
    <div className="sync-review">
      <h2>{title}</h2>
      <p role="status">{summary(preview)}</p>
      {detail && <small>{detail}</small>}
      {conflicts.map((c, i) => {
        const group = c.kind === 'group'
        const remaining = conflicts.slice(i + 1).filter((r) => r.kind === c.kind)
        const select = (value: Choices[string]) => setChoices({ ...choices, [c.id]: value })
        const option = (value: 'local' | 'server') => {
          const name = value === 'local' ? 'local' : source
          return (
            <button className="sub" aria-pressed={choices[c.id] === value} disabled={saving}
              onClick={() => select(value)}>
              Keep {name}{group ? ' group' : ''}
            </button>
          )
        }
        return (
          <section className="decision" key={c.id} aria-label={c.title}>
            <h3>{c.title}</h3>
            <p><strong>Local</strong><br />{c.local}</p>
            <p><strong>{source === 'file' ? 'File' : 'Server'}</strong><br />{c.server}</p>
            <div className="flex">
              {option('local')}
              {option('server')}
              {c.both && (
                <button className="sub" disabled={saving} aria-pressed={choices[c.id] === 'both'}
                  onClick={() => select('both')}>Keep both</button>
              )}
            </div>
            {!!remaining.length && (
              <button className="action accent" disabled={saving || !choices[c.id]}
                onClick={() => {
                  const next = { ...choices }
                  for (const r of remaining)
                    if (choices[c.id] !== 'both' || r.both) next[r.id] = choices[c.id]
                  setChoices(next)
                }}>
                Apply to all remaining conflicts of this type
              </button>
            )}
          </section>
        )
      })}
      {!!removals.length && (
        <section className="decision">
          <h3>Confirm removals</h3>
          {removals.map((r) => (
            <p key={r.target + r.key}>
              {r.title}<br /><small>Remove from {r.target === 'local' ? 'this device' : 'server'}</small>
            </p>
          ))}
        </section>
      )}
      {!allChosen && <p>Choose a version for each unresolved conflict.</p>}
      <button className="primary wide" disabled={!allChosen || saving}
        onClick={async () => {
          setSaving(true)
          try {
            await apply(choices)
          } catch (err) {
            toast(err)
          } finally {
            sheet(null)
          }
        }}>
        {saving ? state.syncPhase || 'Saving…' : removals.length ? 'Apply changes and confirm removals' : 'Apply changes'}
      </button>
      <button className="sub wide" disabled={saving} onClick={() => sheet(null)}>
        {source === 'file' ? 'Cancel' : 'Review later'}
      </button>
    </div>
  )
}
