// Who works on a task: each with their role, what they have in hand and since when.

import { lasted } from './deploys.js'
import { el, moment } from './dom.js'
import { nameOf } from './named.js'
import { sigil } from './sigils.js'

/** @import { Member, Parts, Row, Task } from './answers.js' */

/** What a member does who has nothing in hand, in words. */
const RESTS = { working: 'At work', idle: 'At rest', headless: 'Wakes for messages', down: 'Not running', off: 'Held by its limits' }

/** @typedef {{ name: string, member?: Member, row?: Row, works: boolean, sure: boolean, waits?: string, since: string | null }} Mate `sure`: the row is what they work on now */

/** Sorts behind every moment. */
const LAST = '9999'

/**
 * Those of a task: at work first, the longest first, then who waits, then the others.
 * @param {Task} task @param {Parts} parts @param {Map<string | null, string | null>} taken since when each row is taken
 * @returns {Mate[]}
 */
export function mates(task, { members, tasks, traffic }, taken) {
  const at = (/** @type {Row} */ row) => taken.get(row.id) ?? ''
  const all = [...new Set(task.rows.flatMap(({ owners }) => owners))].map((name) => {
    const member = members?.members.find((one) => one.name === name)
    const works = !task.paused && member?.state === 'working'
    // Who took two has the later one in hand.
    const [row] = task.rows.filter(({ owners }) => owners.includes(name)).sort((a, b) => at(b).localeCompare(at(a)))
    // One with pieces of several tasks may work on any of them.
    const sure = works && !tasks?.tasks.some((other) => other.id !== task.id && other.rows.some(({ owners }) => owners.includes(name)))
    const asks = traffic?.asks.filter((ask) => ask.from === name && ask.task === task.id && ask.state === 'waiting') ?? []
    const [ask] = works ? [] : asks.sort((a, b) => a.since.localeCompare(b.since))
    return { name, member, row, works, sure, waits: ask?.to, since: ask?.since ?? (sure && row ? at(row) || null : null) }
  })
  const place = (/** @type {Mate} */ { works, waits }) => (works ? 0 : waits ? 1 : 2)
  return all.sort((a, b) => place(a) - place(b) || (a.since ?? LAST).localeCompare(b.since ?? LAST))
}

/** The role in words; nothing for a member that nobody knows. @param {Mate} mate */
const role = ({ member }) => (member?.role ? nameOf(member.role).replaceAll('-', ' ') : '')

/** @param {Mate} mate */
const state = ({ works, waits }) => (works ? 'works' : waits ? 'waits' : 'rests')

/** How long already; nothing where nobody can tell. @param {Mate} mate */
const long = ({ since }) => (since ? lasted(Math.max(60_000, Date.now() - Date.parse(since))) : '')

/** The emblem of their role, if it has one. @param {Mate} mate @param {Parts} parts @param {number} size */
const emblem = ({ member }, { look }, size) => sigil(member && look?.sigils[member.role ?? ''], size) ?? ''

/** The tile: the emblem of each kind of worker with how many there are, the most first. @param {Mate[]} all @param {Parts} parts */
export function crew(all, parts) {
  if (!all.length) return el('p', 'quiet', 'nobody')
  /** @type {Map<string, Mate[]>} */
  const kinds = new Map()
  for (const mate of all) kinds.set(role(mate), [...(kinds.get(role(mate)) ?? []), mate])
  const list = [...kinds].sort(([a, some], [b, more]) => more.length - some.length || a.localeCompare(b))
  const one = el('div', 'kinds', ...list.map(([name, some]) => el('span', '', emblem(some[0], parts, 32) || el('small', '', name || 'not known'), el('b', '', `${some.length}`))))
  one.role = 'img'
  one.ariaLabel = list.map(([name, { length }]) => `${length} ${name ? `${name}${length > 1 ? 's' : ''}` : 'not known here'}`).join(', ')
  return one
}

/** The page of the tile: who waits for another hangs below them. @param {Mate[]} all @param {Parts} parts */
export function everyone(all, parts) {
  if (!all.length) return el('ul', '', el('li', 'quiet', 'Nobody is on it.'))
  const under = (/** @type {Mate} */ { waits }) => all.find(({ name, works }) => works && name === waits)
  const list = all.filter((mate) => !under(mate)).flatMap((mate) => [mate, ...all.filter((one) => under(one) === mate)])
  return el('ul', '', ...list.map((mate) => {
    const { name, member, row, works, sure, waits, since } = mate
    const now = works ? ((sure && (row?.label ?? row?.id)) || 'At work') : waits ? `Waits for ${nameOf(waits)}` : member ? RESTS[member.state] : 'Not known here'
    const has = !sure && row ? `has ${row.label ?? row.id ?? 'a piece not shown here'}` : ''
    const from = since ? `since ${moment(since)}` : ''
    return el('li', `${state(mate)}${under(mate) ? ' under' : ''}`,
      emblem(mate, parts, 40),
      el('div', '', el('small', '', [role(mate), nameOf(name)].filter(Boolean).join(', ')), el('b', '', now), el('small', '', [from, has].filter(Boolean).join(', '))),
      el('span', 'long', long(mate)))
  }))
}
