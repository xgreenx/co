// Who works on a task: each with their role, what they have in hand and since when.

import { lasted } from './deploys.js'
import { el, moment } from './dom.js'
import { sigil } from './sigils.js'

/** @import { Member, Parts, Row, Task } from './answers.js' */

/** What a member does who has nothing in hand, in words. */
const RESTS = { working: 'At work', idle: 'At rest', headless: 'Wakes for messages', down: 'Not running', off: 'Held by its limits' }

/** @typedef {{ name: string, member?: Member, row?: Row, works: boolean, waits?: string, since: string | null }} Mate */

/**
 * Those of a task: at work first, the longest first, then who waits, then the others.
 * @param {Task} task @param {Parts} parts @param {Map<string | null, string | null>} taken since when each row is taken
 * @returns {Mate[]}
 */
export function mates(task, { members, traffic }, taken) {
  const at = (/** @type {Row} */ row) => taken.get(row.id) ?? ''
  const all = [...new Set(task.rows.flatMap(({ owners }) => owners))].map((name) => {
    const member = members?.members.find((one) => one.name === name)
    const works = !task.paused && member?.state === 'working'
    // Who took two has the later one in hand.
    const [row] = task.rows.filter(({ owners }) => owners.includes(name)).sort((a, b) => at(b).localeCompare(at(a)))
    const asks = traffic?.asks.filter((ask) => ask.from === name && ask.task === task.id && ask.state === 'waiting') ?? []
    const [ask] = works ? [] : asks.sort((a, b) => a.since.localeCompare(b.since))
    return { name, member, row, works, waits: ask?.to, since: ask?.since ?? (works && row ? at(row) || null : null) }
  })
  const place = (/** @type {Mate} */ { works, waits }) => (works ? 0 : waits ? 1 : 2)
  return all.sort((a, b) => place(a) - place(b) || (a.since ?? '~').localeCompare(b.since ?? '~'))
}

/** The role in words; nothing for a member that nobody knows. @param {Mate} mate */
const role = ({ member }) => member?.role?.replaceAll('-', ' ') ?? ''

/** @param {Mate} mate */
const state = ({ works, waits }) => (works ? 'works' : waits ? 'waits' : 'rests')

/** How long already; nothing where nobody can tell. @param {Mate} mate */
const long = ({ since }) => (since ? lasted(Math.max(60_000, Date.now() - Date.parse(since))) : '')

/** The emblem of their role, if it has one. @param {Mate} mate @param {Parts} parts @param {number} size */
const emblem = ({ member }, { look }, size) => sigil(member && look?.sigils[member.role ?? ''], size) ?? ''

/** The tile: each by their role, with how long they have had what is in hand. @param {Mate[]} all @param {Parts} parts */
export const crew = (all, parts) =>
  all.length
    ? el('ul', 'some', ...all.map((mate) => {
      const { name, member, row, works, waits } = mate
      const has = row?.label ?? row?.id ?? ''
      const one = el('li', state(mate), emblem(mate, parts, 20), el('span', '', role(mate) || name), ...(has ? [el('span', 'has', has)] : []), el('small', '', works ? long(mate) || 'at work' : waits ? 'waits' : 'rests'))
      one.title = name
      return one
    }))
    : el('p', 'quiet', 'nobody')

/** The page of the tile: who waits for another hangs below them. @param {Mate[]} all @param {Parts} parts */
export function everyone(all, parts) {
  if (!all.length) return el('ul', '', el('li', 'quiet', 'Nobody is on it.'))
  const under = (/** @type {Mate} */ { waits }) => all.find(({ name, works }) => works && name === waits)
  const list = all.filter((mate) => !under(mate)).flatMap((mate) => [mate, ...all.filter((one) => under(one) === mate)])
  return el('ul', '', ...list.map((mate) => {
    const { name, member, row, works, waits, since } = mate
    const now = works ? (row?.label ?? row?.id ?? 'At work') : waits ? `Waits for ${waits}` : member ? RESTS[member.state] : 'Not known here'
    const has = !works && row ? `has ${row.label ?? row.id ?? 'a piece not shown here'}` : ''
    const from = since ? `since ${moment(since)}` : ''
    return el('li', `${state(mate)}${under(mate) ? ' under' : ''}`,
      emblem(mate, parts, 40),
      el('div', '', el('small', '', [role(mate), name].filter(Boolean).join(', ')), el('b', '', now), el('small', '', [from, has].filter(Boolean).join(', '))),
      el('span', 'long', long(mate)))
  }))
}
