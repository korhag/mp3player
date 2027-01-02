import { test } from 'node:test'
import assert from 'node:assert/strict'
import { randomUUID } from 'node:crypto'
import { openStore } from '../server/store.mjs'
import { episode, feed_url, fixture, show } from './fixtures.mjs'

const favorite = 'fav:' + feed_url
const identity = { feed_url, guid: episode.guid }
const episodeKey = 'episode:' + JSON.stringify([feed_url, episode.guid])
const clip = { id: randomUUID(), episode: identity, title: 'Interview',
  range: { start_ms: 2500, end_ms: 12000 }, modified_ms: 10 }
const note = { id: randomUUID(), target: { kind: 'clip', id: clip.id }, text: 'Ferry', modified_ms: 10 }
const list = { id: randomUUID(), name: 'Travel', members: [note.target, { kind:'note', id: note.id }], modified_ms: 10 }
const ck = 'clip:' + clip.id, nk = 'note:' + note.id, lk = 'list:' + list.id
const initial = { [favorite]:show, [episodeKey]:episode, [ck]:clip, [nk]:note, [lk]:list }
const seed = (t, records = initial) => {
  const store = openStore(':memory:')
  t.after(() => store.db.close())
  const { preview, commit } = store
  const prepare = (rows, opts = {}) => {
    const changes = Object.entries(rows).map(([key,value]) => ({key,value,base:opts.base?.[key]}))
    const batch = { batch:randomUUID(), mode:'sync', since:0, known:Object.keys(rows), ...opts, changes }
    delete batch.base
    const p = preview(batch)
    const body = { ...batch, token:p.token, decisions:{}, confirmRemovals:false }
    return { ...p, body, apply: (args = {}) => commit({ ...body,...args }) }
  }
  const state = () => Object.fromEntries(store.db.prepare('SELECT * FROM records').all()
    .map(r => [r.key,JSON.parse(r.value)]))
  const {rev, library} = prepare(records).apply()
  return { ...store, prepare, state, rev, library, known:Object.keys(records) }
}
test('preview is read only, directions preserve unrelated records, retries are exact', t => {
  const { prepare, state, rev, commit } = seed(t)
  const more = { ...show, feed_url:'https://example.org/two' }
  const rows = { ['fav:' + more.feed_url]:more }
  const out = prepare(rows, {mode:'export'})
  assert.equal(out.added, 1)
  assert.equal(Object.keys(state()).length, 5)
  const reply = out.apply()
  assert.deepEqual(reply.changes, [])
  assert.equal(reply.rev, 0)
  assert.equal(Object.keys(state()).length, 6)
  const before = state()
  const input = prepare({}, {mode:'import',since:rev}).apply()
  assert.deepEqual(input.accepted, [])
  assert.equal(input.changes.length, 6)
  assert.deepEqual(state(), before)
  assert.deepEqual(commit(out.body),reply)
  assert.throws(() => out.apply({confirmRemovals:true}), {status:409})
  assert.equal(prepare(before, {known:Object.keys(before)}).apply().changes.length, 0)
})

test('automatic merge combines edits to separate fields and never treats absence as deletion', t => {
  const {prepare, known, rev, state} = seed(t)
  const renamed = {...clip, title:'Harbor'}
  const resized = {...clip, range:{start_ms:1000,end_ms:18000}}
  const opts = {since:rev, known, base:initial}
  prepare({[ck]:renamed},opts).apply()
  const auto = prepare({[ck]:resized},opts)
  assert.equal(auto.conflicts.length,0)
  const r = auto.apply()
  assert.deepEqual(state()[ck],{...resized,title:'Harbor'})
  assert.deepEqual(r.changes[0].value,state()[ck])
  assert.deepEqual(prepare({}, {since:r.rev,known:[]}).apply().changes.length,5)
  assert.equal(prepare({}, {since:r.rev,known}).apply().changes.length,0)
  assert.equal(state()[nk].text,'Ferry')
})

test('two edits to clip and note preserve both ranges, targets and list links once', t => {
  const { prepare, known, rev, state } = seed(t)
  const opts = {since:rev,known,base:initial}
  prepare({[ck]:{...clip,title:'A'},[nk]:{...note,text:'North'}},opts).apply()
  const rows = {[ck]:{...clip,title:'B'},[nk]:{...note,text:'South'}}
  const p = prepare(rows,opts)
  assert.deepEqual(p.conflicts.map(c => c.kind),['clip','note'])
  assert(p.conflicts.every(c => c.both))
  assert.equal(p.apply().pending,2)
  const again = prepare(rows,opts)
  const decisions = {[ck]:'both',[nk]:'both'}
  const r = again.apply({decisions})
  assert.deepEqual(again.apply({decisions}), r)
  const data = state()
  const copy = Object.values(data).find(v => v.title === 'B')
  assert.equal(data[ck].title,'A')
  assert.equal(data[nk].text,'North')
  const south = Object.values(data).find(v => v.text === 'South')
  assert.equal(south.target.id, copy.id)
  assert.equal(data[lk].members.length,4)
  assert.deepEqual(copy.episode,identity)
  assert.equal(Object.keys(data).length,7)
})

test('repeating an export with both versions does not multiply notes or edited copies', t => {
  const {prepare,state} = seed(t)
  const rows = {[nk]:{...note,text:'South'}, [ck]:{...clip,title:'Other range'}}
  const decisions = {[ck]:'both',[nk]:'both'}
  const send = () => prepare(rows, {mode:'export'}).apply({decisions})
  send()
  const first = state()
  assert.equal(Object.keys(first).length,7)
  assert.equal(send().added,0)
  assert.deepEqual(state(),first)
  const fork = Object.values(first).find(v => v.text === 'South')
  const key = 'note:' + fork.id
  prepare({[key]:{...fork,text:'Revised'}},{base:first}).apply()
  assert.equal(send().added,1)
  assert.equal(state()[key].text,'Revised')
  assert.equal(send().added,0)
})

test('keeping a single note while preserving both clips respects the explicit decision', t => {
  const {prepare,state} = seed(t)
  const rows = {[nk]:{...note,text:'South'}, [ck]:{...clip,title:'Other range'}}
  prepare(rows).apply({decisions:{[ck]:'both',[nk]:'server'}})
  assert.deepEqual(Object.keys(state()).filter(k=>k.startsWith('note:')),[nk])
  assert.equal(state()[nk].text,note.text)
})

test('import keeps both versions through immediate two-way sync without another decision', t => {
  const {prepare,state,rev,known} = seed(t)
  const rows = {...initial,[nk]:{...note,text:'South'}, [ck]:{...clip,title:'Revised'}}
  const incoming = prepare(rows,{mode:'import',since:rev})
  const r = incoming.apply({decisions:{[ck]:'both',[nk]:'both'}})
  const local = {...rows}
  for (const {key,value} of r.changes) local[key] = value
  const base = Object.fromEntries(r.baseline.map(c=>[c.key,c.value]))
  assert.equal(base[ck].title,'Interview')
  assert.equal(Object.keys(local).length,7)
  assert.equal(Object.keys(state()).length,5)
  const pending = Object.fromEntries(r.changes.filter(c=>!Object.is(c.value,null))
    .map(c=>[c.key,c.value]))
  const sync = prepare(pending,{known:Object.keys(local),since:rev,base})
  assert.deepEqual(sync.conflicts,[])
  const ack = sync.apply()
  assert.equal(ack.pending,0)
  assert.equal(state()[ck].title,'Revised')
  assert.equal(state()[nk].text,'South')
  assert.equal(Object.keys(state()).length,7)
  const other = prepare({}, {known,since:rev}).apply()
  assert.equal(other.changes.length,5)
  assert.equal(prepare({}, {since:ack.rev,known:Object.keys(local)}).apply().changes.length,0)
})

test('an offline removal is still visible after unrelated automatic changes advance the cursor', t => {
  const {prepare,state,rev,known} = seed(t,{[episodeKey]:episode,[ck]:clip,[nk]:note})
  prepare({[nk]:null},{known,since:rev,base:initial}).apply({confirmRemovals:true})
  const second = 'show:' + feed_url
  const auto = prepare({[second]:{...show,episodes:[]}},{known,since:rev})
  assert.equal(auto.removals.length,1)
  const partial = auto.apply()
  assert.equal(partial.removed,0)
  assert(partial.rev > rev)
  const review = prepare({}, {known:[...known,second],since:partial.rev})
  assert.deepEqual(review.removals.map(r=>r.key),[nk])
  const done = review.apply({confirmRemovals:true})
  assert.equal(done.removed,1)
  assert.equal(state()[second].title,show.title)
})

test('an inbound list change linked to a removal waits for the same confirmation', t => {
  const {prepare,rev,known} = seed(t)
  prepare({[nk]:null},{known,since:rev,base:initial}).apply({confirmRemovals:true})
  const pending = prepare({}, {known,since:rev}).apply()
  assert.equal(pending.rev,rev)
  assert.deepEqual(pending.changes,[])
  const approved = prepare({}, {known,since:pending.rev}).apply({confirmRemovals:true})
  assert.equal(approved.changes.find(c=>c.key===nk).value,null)
  assert.deepEqual(approved.changes.find(c=>c.key===lk).value.members,[note.target])
})

test('group conflicts are per show, Apply to All preserves unrelated placements and stable IDs', t => {
  const other = 'https://example.org/other'
  const feeds = [feed_url,other]
  const groups = [{Group:{name:'News',shows:feeds}}]
  const records = { [favorite]:show, ['fav:'+other]:{...show,feed_url:other,title:'Night'}, groups }
  const {prepare,state,known} = seed(t,records)
  const local = [{Group:{name:'Travel',shows:feeds}}]
  const p = prepare({groups:local},{known})
  assert.deepEqual(p.conflicts.map(c=>c.title),[show.title,'Night'])
  assert(p.conflicts.every(c=>c.kind === 'group' && c.local === 'Travel' && c.server === 'News' && !c.both))
  const decisions = Object.fromEntries(p.conflicts.map(c=>[c.id,'local']))
  p.apply({decisions})
  const current = state().groups
  assert.equal(current[0].Group.name,'Travel')
  assert(current[0].Group.id)
  assert.equal(prepare({groups:current},{known}).conflicts.length,0)
  assert.deepEqual(state().groups,current)
})

test('unconfirmed removals and links wait while unrelated work proceeds, then confirm all at once', t => {
  const {prepare, state, rev, known} = seed(t)
  const options = {known:known.filter(k=>![nk,ck].includes(k)),since:rev,base:initial}
  const rows = {[ck]:null,[nk]:null,[lk]:{...list,members:[]}, ['show:'+feed_url]:{...show,episodes:[]}}
  const auto = prepare(rows, options)
  assert.equal(auto.removals.length,2)
  const safe = auto.apply()
  assert.equal(safe.removed,0)
  assert.equal(state()[ck].title,clip.title)
  assert.equal(state()[lk].members.length,2)
  assert(state()['show:'+feed_url])
  const review = prepare(rows,options)
  const done = review.apply({confirmRemovals:true})
  assert.equal(done.removed,2)
  assert.equal(state()[ck],null)
  assert.equal(state()[nk],null)
  assert.deepEqual(state()[lk].members,[])
  const inbound = prepare(initial, {mode:'import',known,since:rev,base:initial})
  assert.equal(inbound.removals.length,2)
  assert.equal(inbound.apply({confirmRemovals:true}).changes.filter(r=>r.value===null).length,2)
})

test('retaining an edited note also retains its clip and duplicate removals are acknowledged', t => {
  const {prepare,state,known,rev} = seed(t)
  const opts = {since:rev,known,base:initial}
  prepare({[nk]:{...note,text:'Revised'}},opts).apply()
  const remove = {[nk]:null, [ck]:null}
  const p = prepare(remove,opts)
  assert.deepEqual(p.conflicts.map(c=>c.id),['delete:'+nk])
  const reply = p.apply({confirmRemovals:true,decisions:{['delete:'+nk]:'server'}})
  assert.equal(reply.removed,0)
  assert.equal(state()[nk].text,'Revised')
  assert.equal(state()[ck].id,clip.id)
  assert(reply.changes.some(c=>c.key===ck && c.value.id===clip.id))
  prepare(remove,{...opts,base:state()}).apply({confirmRemovals:true})
  const replay = prepare(remove,opts)
  assert.equal(replay.removals.length,0)
  assert.deepEqual(replay.apply().accepted.sort(),[ck,nk].sort())
})

test('broken clip and episode references cannot replace a valid library', t => {
  const {prepare,state} = seed(t)
  const before = state()
  assert.throws(()=>prepare({[ck]:{...clip,episode:{...identity,guid:'missing'}}},{base:initial}),{status:400})
  assert.deepEqual(state(),before)
})

test('unstarring a legacy feed retains the episode that supplies a saved clip', t => {
  const {prepare,state,rev,known} = seed(t,{[favorite]:{...show,episodes:[episode]},[ck]:clip,[nk]:note})
  const remove = prepare({[favorite]:null},{known,since:rev,base:state(),mode:'export'})
  assert.deepEqual(remove.removals.map(r=>r.key),[favorite])
  remove.apply({confirmRemovals:true})
  const rows = state()
  assert.equal(rows[favorite],null)
  assert.equal(rows[episodeKey].guid,rows[ck].episode.guid)
  assert.equal(rows[nk].target.id,rows[ck].id)
})

test('stale previews, concurrent delete and edit, and restore cannot silently replace work', t => {
  const {prepare,state,known,rev,db,restore,library} = seed(t)
  const opts = {known, since:rev,base:initial}
  const del = prepare({[nk]:null},opts)
  prepare({[nk]:{...note,text:'Later'}},opts).apply()
  assert.throws(()=>del.apply({confirmRemovals:true}),{status:409})
  const stale = prepare({[nk]:null},opts)
  assert.equal(stale.conflicts[0].local,'Removed')
  stale.apply({confirmRemovals:true})
  assert.equal(state()[nk].text,'Later')
  prepare({[nk]:null},{...opts,base:state()}).apply({confirmRemovals:true})
  assert.equal(state()[nk],null)
  const backup = db.prepare('SELECT id FROM metadata_backups ORDER BY id DESC LIMIT 1').get()
  restore(backup.id)
  assert.equal(state()[nk].text,'Later')
  assert.throws(()=>prepare({}, {library}), {status:409})
})

test('private API strips nested credentials and paths, rejects partial objects and blocks old writers', async t => {
  const {api,close} = await fixture()
  t.after(close)
  const row = {key:favorite,value:{...show, podcast_index_secret:'PRIVATE',extra:{secret:'PRIVATE'},
    episodes:[{...episode,local_path:'PRIVATE', apiKey:'PRIVATE'}]}}
  const req = {batch:randomUUID(),mode:'sync',known:[favorite],since:0,changes:[row]}
  const preview = await (await api('sync/preview',req)).json()
  assert(preview.token)
  const body = {...req,token:preview.token,decisions:{},confirmRemovals:false}
  const reply = await (await api('sync/commit',body)).json()
  assert.equal(reply.batch,body.batch)
  const checked = await (await api('sync',{batch:'read',since:0,changes:[]})).text()
  assert(!checked.includes('PRIVATE'))
  assert.equal((await api('sync',{...req,batch:'old'})).status,409)
  for (const bad of [{key:favorite}, {key:'progress:file:///private',value:null},
    {key:favorite,value:{...show, episodes:[{...episode,audio_url:'C:/local.mp3'}]}}])
    assert.equal((await api('sync/preview',{...req,changes:[bad]})).status,400)
})
