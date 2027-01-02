import { createHash } from 'node:crypto'
import { isDeepStrictEqual as same } from 'node:util'
import { portable, validKey } from './portable.mjs'

// A stable ID for a migrated group or a preserved version makes repeat imports
// converge, even if each side starts with an independent legacy backup.
export function digest(value) {
  return createHash('sha256').update(JSON.stringify(value)).digest('hex')
}
function stableId(value) {
  const s = digest(value)
  return [s.slice(0, 8), s.slice(8, 12), '5' + s.slice(13, 16), 'a' + s.slice(17, 20), s.slice(20, 32)].join('-')
}
function requireValid(ok) {
  if (!ok) throw Object.assign(Error('Invalid metadata sync request'), { status: 400 })
}
const podcast = key => !/^(progress|playlist):/.test(key)
const keyOf = i => i.kind + ':' + (i.kind === 'episode' ? JSON.stringify([i.id.feed_url, i.id.guid]) : i.id)
const unique = (rows, id) => [...new Map(rows.map(r => [id(r), r])).values()]
const clock = ms => Math.floor(ms / 60000) + ':' + String(Math.floor(ms / 1000) % 60).padStart(2, '0') +
  (ms % 1000 ? '.' + String(ms % 1000).padStart(3, '0') : '')
function label(key, v) {
  if (v === null) return 'Removed'
  if (v?.range) return v.title + ' · ' + clock(v.range.start_ms) + '–' + clock(v.range.end_ms)
  return v?.text || v?.name || v?.title || v?.guid || key
}
function links(key, v) {
  if (!v) return []
  if (key === 'imports') return v.map(keyOf)
  if (key.startsWith('list:')) return v.members.map(keyOf)
  if (key.startsWith('note:')) return [keyOf(v.target)]
  if (key.startsWith('clip:')) return [keyOf({kind:'episode', id:v.episode})]
  if (key.startsWith('star:')) return ['episode:' + key.slice(5)]
  return []
}

// Validate the final graph, so the order of items in a batch is immaterial.
// Only inspect affected relationships. Old libraries may contain an unrelated
// incomplete item that the user still needs to be able to repair.
function checkLinks(remote, writes) {
  const read = key => writes.has(key) ? writes.get(key) : remote.get(key)?.value
  function exists(key) {
    if (read(key)) return true
    if (key.startsWith('show:')) return !!read('fav:' + key.slice(5))
    if (key.startsWith('episode:')) {
      const [feed, guid] = JSON.parse(key.slice(8))
      return read('fav:' + feed)?.episodes.some(e => e.guid === guid)
    }
    return false
  }
  const changed = new Set(writes.keys())
  if ([...writes.values()].includes(null)) {
    for (const key of remote.keys()) {
      if (links(key, read(key)).some(k => writes.get(k) === null)) changed.add(key)
    }
  }
  for (const key of changed) {
    if (!links(key, read(key)).every(exists)) {
      throw Object.assign(Error('Missing linked podcast item. Review the library before syncing.'), {status:400})
    }
  }
}

// Prefer an exact identity, then match an old layout by membership. Equal
// names alone are not enough when two different folders share a name.
function layout(rows, reference = []) {
  const used = new Set(), map = new Map(), names = new Map()
  const groups = reference.flatMap(r => r.Group || [])
  const result = rows.map(({ Show, Group }) => {
    if (Show) {
      map.set(Show, null)
      return { Show }
    }
    const matches = groups.filter(g => !used.has(g.id) && (!Group.id || g.id === Group.id))
    const matchingName = matches.filter(g => g.name === Group.name)
    const overlap = matches.filter(g => g.shows.some(f => Group.shows.includes(f)))
    const matched = overlap.length === 1 && overlap[0].name === Group.name
      ? overlap[0] : matchingName.length === 1 ? matchingName[0] : undefined
    const id = Group.id || matched?.id || stableId(['group', Group.name, [...Group.shows].sort()])
    used.add(id)
    const group = { ...Group, id }
    names.set(id, group)
    for (const f of group.shows) map.set(f, id)
    return { Group: group }
  })
  return { rows: result, map, names }
}

function mergeGroups(local, server, base, favorites, choose, showName) {
  const shared = layout(server), device = layout(local, shared.rows)
  const prior = layout(base || [], shared.rows)
  const names = new Map([...shared.names, ...device.names])
  for (const [id, group] of device.names) {
    const other = shared.names.get(id), before = prior.names.get(id)
    if (!other) continue
    if (before && group.name === before.name) group.name = other.name
    else if (group.name !== other.name && other.name !== before?.name) {
      const side = choose('rename:' + id, 'edit', 'Group name', group.name, other.name, false)
      if (side === 'server') group.name = other.name
    }
    if (before && group.collapsed === before.collapsed) group.collapsed = other.collapsed
  }
  const placement = new Map()
  for (const feed of favorites) {
    const l = device.map.get(feed), s = shared.map.get(feed), b = prior.map.get(feed)
    let dest = l === undefined ? s : l
    if (l !== undefined && s !== undefined && l !== s) {
      // A single move from the shared layout is compatible. Concurrent moves
      // or differing assignments on first contact need a decision per show.
      if (b === l) dest = s
      else if (b !== s) {
        const left = device.names.get(l)?.name || 'Ungrouped'
        const right = shared.names.get(s)?.name || 'Ungrouped'
        const side = choose('group:' + feed, 'group', showName(feed),
          left === right ? left + ' · ' + (l || '').slice(0, 6) : left,
          left === right ? right + ' · ' + (s || '').slice(0, 6) : right, false)
        if (side === 'server') dest = s
      }
    }
    placement.set(feed, dest || null)
  }
  const order = x => x.rows.map(r => r.Show ?? [r.Group.id, r.Group.shows])
  const serverFirst = same(order(device), order(prior))
  const sequence = serverFirst ? [...shared.rows, ...device.rows] : [...device.rows, ...shared.rows]
  const output = [], emitted = new Set(), groupRows = new Map()
  function insert(f) {
    if (!placement.has(f) || emitted.has(f)) return
    emitted.add(f)
    const id = placement.get(f)
    if (!id) output.push({ Show: f })
    else {
      if (!groupRows.has(id)) {
        const row = { ...names.get(id), shows: [] }
        output.push({ Group: row })
        groupRows.set(id, row)
      }
      groupRows.get(id).shows.push(f)
    }
  }
  for (const row of sequence) {
    if (row.Show && !placement.get(row.Show)) insert(row.Show)
    if (row.Group) for (const f of row.Group.shows) if (placement.get(f) === row.Group.id) insert(f)
  }
  for (const f of favorites) insert(f)
  return output
}

function mergeFields(key, local, server, base, choose) {
  const kind = key.split(':')[0]
  if (kind === 'progress') return local
  const merged = { ...server }
  let conflict = false
  for (const field of Object.keys(local)) {
    const l = local[field], s = server[field], b = base?.[field]
    if (same(l, s)) continue
    if (field === 'modified_ms') merged[field] = Math.max(l, s)
    else if (field === 'episodes') {
      const primary = same(l, b) ? s : l
      const other = primary === s ? l : s
      const seen = new Set(primary.map(e => e.guid))
      merged.episodes = [...primary, ...other.filter(e => !seen.has(e.guid))]
    } else if (field === 'members') {
      const ids = rows => new Set(rows.map(keyOf))
      const old = ids(b || []), a = ids(l), z = ids(s)
      merged.members = unique(same(l, b) ? [...s, ...l] : [...l, ...s], keyOf)
        .filter(i => !old.has(keyOf(i)) || (a.has(keyOf(i)) && z.has(keyOf(i))))
    } else if (same(l, b)) continue
    else if (same(s, b)) merged[field] = l
    else if (['fav', 'show', 'episode'].includes(kind)) {
      // Feed metadata is refreshed independently. Prefer known values over
      // incomplete summaries and keep the union of all cached episodes.
      merged[field] = s || l
    } else conflict = true
  }
  if (!conflict) return merged
  const both = ['note', 'clip', 'list', 'playlist'].includes(kind)
  const side = choose(key, kind === 'playlist' ? 'list' : kind,
    kind === 'note' ? 'Note' : label(key, server), label(key, local), label(key, server), both)
  return side === 'local' ? local : side === 'server' ? server : side
}

// Build a plan twice: the preview has no decisions, then the transaction
// recomputes against the same snapshot with the listener's choices.
export function plan(request, remote, decisions = {}, confirm = false) {
  const { mode, known, changes, since } = request
  requireValid(['sync','import','export'].includes(mode) && Array.isArray(changes) &&
    Array.isArray(known) && typeof decisions === 'object' && decisions && !Array.isArray(decisions))
  const pull = mode !== 'export', push = mode !== 'import'
  const present = new Set(known), sent = new Map(), bases = new Map()
  for (const key of present) validKey(key)
  for (const change of changes) {
    requireValid(change && typeof change === 'object' && Object.hasOwn(change, 'value'))
    const { key, value, base } = change
    requireValid(!sent.has(key) && (mode === 'sync' || podcast(key)))
    sent.set(key, portable(key, value))
    if (base !== undefined) bases.set(key, portable(key, base))
    if (value === null) present.delete(key)
    else present.add(key)
  }
  const conflicts = [], removals = [], accepted = new Set()
  const serverWrites = new Map(), localWrites = new Map()
  const unresolved = new Set(), deleted = new Set(), held = new Set()
  const serverValue = k => remote.get(k)?.value
  const deviceValue = k => sent.has(k) ? sent.get(k) : present.has(k) ? serverValue(k) : undefined
  const counts = { added: 0, updated: 0, removed: 0 }
  function choose(id, kind, title, local, server, both) {
    const choice = decisions[id]
    requireValid(!choice || choice === 'local' || choice === 'server' || (both && choice === 'both'))
    conflicts.push({ id, kind, title, local, server, both })
    if (!choice) unresolved.add(id)
    return choice
  }
  const keys = new Set(sent.keys())
  if (pull) for (const [key, row] of remote) {
    if (mode !== 'sync' && !podcast(key)) continue
    const outstanding = row.value === null ? present.has(key) : !present.has(key)
    if (row.rev > since || outstanding || mode === 'import' || key === 'groups') keys.add(key)
  }
  function emit(key, value) {
    if (push && !same(value, serverValue(key))) serverWrites.set(key, value)
    if (pull && (!same(value, deviceValue(key)) ||
        (mode === 'import' && serverValue(key) !== undefined && !same(value, serverValue(key))) ||
        (!sent.has(key) && remote.get(key)?.rev > since))) localWrites.set(key, value)
    if (push && sent.has(key) && (pull || same(value, sent.get(key)))) accepted.add(key)
  }

  // Null is an explicit tombstone. An absent key can only cause an addition.
  // Keep all dependents out of safe automatic writes until the removal is reviewed.
  for (const key of keys) {
    const l = sent.get(key), s = serverValue(key)
    const fromDevice = l === null
    const fromServer = s === null && present.has(key)
    if (!fromDevice && !fromServer) continue
    if (fromDevice && s === null) {
      if (push) accepted.add(key)
      continue
    }
    if ((fromDevice && !push) || (fromServer && !pull)) {
      held.add(key)
      continue
    }
    const value = fromDevice ? s : l
    const before = fromDevice ? bases.get(key) : remote.get(key)?.previous
    const name = label(key, value || before || {})
    removals.push({ key, target: fromDevice ? 'server' : 'local', title: name })
    const overlap = value && (before ? !same(value, before) :
      (fromDevice ? !bases.has(key) || remote.get(key)?.rev > since : !same(l, bases.get(key))))
    if (overlap) {
      const choice = choose('delete:' + key, 'edit', name, fromDevice ? 'Removed' : name,
        fromDevice ? name : 'Removed', false)
      if (!choice) {
        held.add(key)
        continue
      }
      if (choice === (fromDevice ? 'server' : 'local')) {
        emit(key, value)
        continue
      }
    }
    if (!confirm) held.add(key)
    else {
      deleted.add(key)
      if (fromDevice) {
        serverWrites.set(key, null)
        accepted.add(key)
      } else localWrites.set(key, null)
    }
  }
  // Include linked notes (even those created while another device was offline)
  // and membership changes in the same confirmation. A newly edited note must
  // be resolved before a parent clip can disappear.
  const all = new Set([...remote.keys(), ...sent.keys()])
  for (const key of all) {
    if (!key.startsWith('note:')) continue
    const note = sent.get(key) || serverValue(key)
    if (note?.target.kind !== 'clip') continue
    const parent = keyOf(note.target)
    if (held.has(parent)) held.add(key)
    if (!deleted.has(parent) && !held.has(parent)) continue
    if (removals.some(r => r.key === key)) {
      if (held.has(key)) held.add(parent)
      // A decision to preserve an edited note also preserves its clip.
      if (!held.has(key) && !deleted.has(key)) {
        const clip = serverValue(parent) || remote.get(parent)?.previous || bases.get(parent)
        if (clip && mode === 'sync') {
          deleted.delete(parent)
          serverWrites.delete(parent)
          localWrites.delete(parent)
          emit(parent, clip)
        } else held.add(parent)
      }
      continue
    }
    const target = sent.has(parent) && sent.get(parent) === null ? 'server' : 'local'
    if ((target === 'server' && !push) || (target === 'local' && !pull)) continue
    const changed = target === 'server' ? remote.get(key)?.rev > since : sent.has(key) && !same(sent.get(key), bases.get(key))
    const entry = { key, target, title: 'Linked note · ' + note.text }
    removals.push(entry)
    if (changed) {
      const answer = choose('linked:' + key, 'edit', 'Clip and linked note',
        target === 'server' ? 'Clip removed' : note.text,
        target === 'local' ? 'Clip removed' : note.text, false)
      if (answer === target) {
        const clip = serverValue(parent) || remote.get(parent)?.previous || bases.get(parent)
        if (clip && mode === 'sync') {
          deleted.delete(parent)
          serverWrites.delete(parent)
          localWrites.delete(parent)
          emit(parent, clip)
          emit(key, note)
        } else held.add(parent)
        continue
      }
      if (!answer) held.add(parent)
    }
    if (!confirm || held.has(parent)) held.add(key)
    else {
      deleted.add(key)
      if (target === 'server') serverWrites.set(key, null)
      else localWrites.set(key, null)
    }
  }
  for (const key of held) {
    deleted.delete(key)
    serverWrites.delete(key)
    localWrites.delete(key)
    accepted.delete(key)
  }

  const forks = new Map()
  // Compare an earlier copy using its final target, including the preserved
  // clip ID. Never overwrite a previous copy that has since been edited.
  function preserve(key, incoming, seed, parent) {
    let attempt = 0, id, copy, existing, version
    do {
      id = stableId([key, seed, attempt++])
      copy = key.split(':')[0] + ':' + id
      existing = mode === 'import' ? sent.get(copy) : serverValue(copy)
      version = { ...incoming, id }
      if (parent) version.target = { kind: 'clip', id: parent.id }
    } while (existing !== undefined && !same(existing, version))
    forks.set(key, { id, copy })
    emit(copy, version)
  }
  // Resolve ranges before notes even when the client submitted notes first.
  const ordered = [...keys].sort((a, b) => Number(b.startsWith('clip:')) - Number(a.startsWith('clip:')))
  for (const key of ordered) {
    if (key === 'groups' || deleted.has(key) || held.has(key)) continue
    const l = sent.get(key), s = serverValue(key), b = bases.get(key)
    if (l === null || s === null) continue
    // For an unchanged local list we only know the new server membership.
    // Its old membership may still include an item waiting for confirmation.
    if (held.size && !sent.has(key) && present.has(key) && key.startsWith('list:')) continue
    if ([...links(key, l), ...links(key, s), ...links(key, b)].some(k => held.has(k))) continue
    if (l === undefined && s === undefined) continue
    let result
    if (l === undefined || s === undefined) result = l ?? s
    else if (same(l, s)) result = s
    else if (key === 'imports') result = unique([...l, ...s], keyOf)
    else if (same(l, b) && !key.startsWith('fav:')) result = s
    else if (same(s, b) && !key.startsWith('fav:')) result = l
    else result = mergeFields(key, l, s, b, choose)
    if (result === undefined) continue
    if (result === 'both') {
      const original = mode === 'import' ? l : s
      const incoming = mode === 'import' ? s : l
      const parent = incoming.target?.kind === 'clip' && forks.get(keyOf(incoming.target))
      preserve(key, incoming, incoming, parent)
      result = original
    }
    emit(key, result)
  }

  // Fork a clip's annotations onto its second range. Keep memberships for both
  // versions. Stable fork IDs also make a repeated one-way import a no-op.
  for (const key of all) {
    if (!key.startsWith('note:') || held.has(key) || deleted.has(key) ||
        forks.has(key) || unresolved.has(key) || decisions[key]) continue
    const source = mode === 'import' ? serverValue(key) : sent.get(key) || serverValue(key)
    if (!source || source.target.kind !== 'clip') continue
    const fork = forks.get(keyOf(source.target))
    if (!fork) continue
    preserve(key, source, fork.id, fork)
  }
  if (deleted.size || forks.size || held.size) {
    for (const key of all) {
      if (key !== 'imports' && !key.startsWith('list:')) continue
      if (held.has(key) || deleted.has(key) || unresolved.has(key)) continue
      const row = serverWrites.get(key) || localWrites.get(key) || serverValue(key) || sent.get(key)
      if (!row) continue
      const members = key === 'imports' ? row : row.members
      const items = unique(members.flatMap(i => {
        const k = keyOf(i)
        if (deleted.has(k)) return []
        return forks.has(k) ? [i, { ...i, id: forks.get(k).id }] : [i]
      }), keyOf)
      if (!same(items, members)) emit(key, key === 'imports' ? items : { ...row, members: items })
    }
  }

  const favorites = new Set()
  for (const key of new Set([...present, ...all])) {
    if (key.startsWith('fav:') && !deleted.has(key) &&
        (present.has(key) || serverValue(key))) favorites.add(key.slice(4))
  }
  if (!held.has('groups') && !deleted.has('groups') &&
      (sent.get('groups') || serverValue('groups')) &&
      ![...held].some(key => key.startsWith('fav:'))) {
    const before = unresolved.size
    const layout = mergeGroups(sent.get('groups') || [], serverValue('groups') || [],
      bases.get('groups'), favorites, choose,
      feed => sent.get('fav:' + feed)?.title || serverValue('fav:' + feed)?.title || feed)
    if (unresolved.size === before) emit('groups', layout)
  }

  // Older clients may have stored an episode only inside its favorite show.
  // Unstarring that show must not orphan an independently saved clip, note
  // or list item. Retain just the referenced sources as ordinary saved rows.
  if (push && [...deleted].some(key => key.startsWith('fav:'))) {
    for (const key of all) {
      const value = serverWrites.has(key) ? serverWrites.get(key) : serverValue(key)
      for (const ref of links(key, value)) {
        if (serverWrites.has(ref) || remote.has(ref)) continue
        const episode = ref.startsWith('episode:')
        if (!episode && !ref.startsWith('show:')) continue
        const [feed, guid] = episode ? JSON.parse(ref.slice(8)) : [ref.slice(5)]
        const favorite = 'fav:' + feed
        if (serverWrites.get(favorite) !== null) continue
        const show = serverValue(favorite)
        if (!show) continue
        if (episode) {
          const source = show.episodes.find(e => e.guid === guid)
          if (source) emit(ref, { ...source, feed_url: feed })
        } else emit(ref, { ...show, episodes: [] })
      }
    }
  }
  checkLinks(remote, serverWrites)
  for (const key of new Set([...serverWrites.keys(), ...localWrites.keys()])) {
    const toServer = serverWrites.has(key)
    if (mode === 'import' && same(deviceValue(key), localWrites.get(key))) continue
    if ((toServer ? serverWrites : localWrites).get(key) === null) counts.removed++
    else if (toServer ? !serverValue(key) : !present.has(key)) counts.added++
    else counts.updated++
  }
  // A skipped remote-only dependent has no local edit to resubmit. Keep its
  // revision visible until the corresponding removal has been dealt with.
  const deferred = [...keys].some(key => !sent.has(key) && serverValue(key) &&
    remote.get(key).rev > since && !localWrites.has(key) && key !== 'groups')
  return { ...counts, conflicts, removals, serverWrites, localWrites, deferred,
    accepted: [...accepted], pending: unresolved.size + held.size }
}
