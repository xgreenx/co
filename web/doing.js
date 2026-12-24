// What a member does right now: the piece they hold, since when, and whether they are at work.

import { lasted } from './deploys.js'
import { called, el, moment } from './dom.js'
import { nameOf } from './named.js'

/** @import { Member, Parts, Row } from './answers.js' */

/** How a member stands, in words. */
export const STANDS = { working: 'At work', idle: 'At rest', headless: 'Wakes for messages', down: 'Not running', off: 'Held by its limits' }

/** The open pieces a member holds, the one taken last first. @param {string} name @param {Parts} parts */
const pieces = (name, { tasks }) =>
  (tasks?.tasks ?? [])
    .flatMap((task) => task.rows.filter(({ owners }) => owners.includes(name)).map((row) => ({ task, row })))
    .sort((a, b) => Date.parse(b.row.taken ?? '1970') - Date.parse(a.row.taken ?? '1970'))

/** How long they hold it; nothing where the plan names them itself. @param {Row} row */
const held = ({ taken }) => (taken ? `for ${lasted(Math.max(60_000, Date.now() - Date.parse(taken)))}` : '')

/** @param {Member | undefined} member */
const stands = (member) => (member ? `${STANDS[member.state]}${member.since ? ` since ${moment(member.since)}` : ''}` : '')

/** What a member does, in two or three lines. @param {string} name @param {Parts} parts */
export function doing(name, parts) {
  const member = parts.members?.members.find((one) => one.name === name)
  const stand = el('small', 'quiet', stands(member))
  const [now, ...more] = pieces(name, parts)
  if (!now) {
    if (!parts.tasks || member?.state === 'idle') return el('p', 'doing', el('b', '', stands(member)))
    return el('p', 'doing', el('b', '', 'On no piece shown here'), stand)
  }
  const others = more.length ? `and ${more.length} more ${more.length > 1 ? 'pieces' : 'piece'}` : ''
  const long = [[called(now.task), held(now.row)].filter(Boolean).join(' '), others].filter(Boolean).join(', ')
  return el('p', 'doing',
    el('b', '', now.row.label ?? now.row.id ?? 'A piece not shown here'),
    el('span', '', long),
    stand)
}
