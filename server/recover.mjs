// Run as the server owner with the Soundkeep service stopped. The restore
// operation stays local to the host and is never exposed as an HTTP route.
import { accessSync } from 'node:fs'
import { homedir } from 'node:os'
import { join } from 'node:path'
import { openStore } from './store.mjs'

const file = join(process.env.SOUNDKEEP_DATA || join(homedir(), '.local/share/soundkeep-server'), 'library.sqlite')
accessSync(file)
const { db, restore } = openStore(file)
try {
  const [action, id] = process.argv.slice(2)
  if (action === 'list') {
    for (const row of db.prepare('SELECT id, created FROM metadata_backups ORDER BY id DESC').all())
      console.log(row.id, new Date(row.created).toISOString())
  } else if (action === 'restore' && /^[1-9]\d*$/.test(id)) {
    restore(Number(id))
    console.log('Restored podcast metadata. Reconnect each device to review the restored library.')
  } else {
    process.exitCode = 1
    console.error('Use node server/recover.mjs list or node server/recover.mjs restore BACKUP_ID')
  }
} finally {
  db.close()
}
