// @ts-nocheck
// What the members and the tasks do, read from the answers: how each member stands now, and what happened once.

import { firstTasks } from './orbits.js'

/** @import { Act, Day, Happened, Members, Moves, Moved, Standing, Tasks } from './answers.js' */

/** The owner, as a blocker names whom it goes to. */
const OWNER = 'owner'

/**
 * How each member stands: at work, waiting for the one it asked, or at rest; and at which task, by its last ask or its
 * first open row.
 * @param {Members} members
 * @param {Tasks} tasks
 * @param {Moves} moves
 * @returns {Standing[]}
 */
export function standings({ members }, { tasks }, { asks }) {
  const first = firstTasks(tasks)
  return members.map(({ name, role, state }) => {
    const working = state === 'working'
    const ask = working ? undefined : last(asks.filter((ask) => ask.from === name && ask.state === 'waiting'))
    const now = working ? 'work' : ask ? 'wait' : 'rest'
    return { name, role, state: now, task: ask?.task ?? first.get(name)?.id ?? null, to: ask?.to ?? null }
  })
}

/**
 * The latest of some asks.
 * @param {Moves['asks']} asks
 */
function last(asks) {
  return asks.reduce((/** @type {Moves['asks'][number] | undefined} */ a, b) => (a && a.since >= b.since ? a : b), undefined)
}

/**
 * What happened, oldest first. An act has the same id in every answer that holds its event; of equal events in one
 * second each after the first has its number in it.
 * @param {Day['events']} events
 * @param {Moves['messages']} messages
 * @returns {Act[]}
 */
export function acts(events, messages) {
  /** @type {Map<string, number>} */
  const seen = new Map()
  const own = events.flatMap(did).map((act) => {
    const nth = (seen.get(act.id) ?? 0) + 1
    seen.set(act.id, nth)
    return nth > 1 ? { ...act, id: `${act.id} #${nth}` } : act
  })
  return [...own, ...messages.map(said)].sort((a, b) => Date.parse(a.at) - Date.parse(b.at))
}

/**
 * @param {Moved} message
 * @returns {Act}
 */
function said({ id, at, from, to, kind, task }) {
  return { id, at, act: 'say', from, to, what: kind, task }
}

/**
 * What one event of a task shows; a member who is not named flies nowhere.
 * @param {Happened} event
 * @returns {Act[]}
 */
function did(event) {
  const { at, task, by } = event
  const id = [at, by, task, event.kind, 'pr' in event ? event.pr : 'to' in event ? event.to : ''].join(' ')
  /** @param {string | null} who @returns {Act[]} */
  const fly = (who) => [{ id: `${id} fly`, at, act: 'fly', who: who ?? 'nobody', task }]
  switch (event.kind) {
    case 'created':
      return [{ id, at, act: 'planet', task, what: 'born' }]
    case 'moved':
      return [{ id, at, act: 'planet', task, what: 'moved', orbit: event.to }]
    case 'stepped':
      return [{ id, at, act: 'planet', task, what: 'stepped' }]
    case 'blocked': {
      /** @type {Act[]} */
      const asks = by && event.to === OWNER ? [{ id: `${id} say`, at, act: 'say', from: by, to: [null], what: 'ask', task }] : []
      return [{ id, at, act: 'planet', task, what: 'blocked' }, ...asks]
    }
    case 'resolved':
      return [{ id, at, act: 'planet', task, what: 'freed' }]
    case 'assigned':
      return fly(event.to)
    case 'taken':
      return fly(by)
    case 'linked':
      return [...fly(by), { id, at, act: 'moon', task, pr: event.pr, what: 'linked' }]
    case 'settled':
      return [{ id, at, act: 'moon', task, pr: event.pr, what: event.state }]
    case 'judged': {
      const what = event.decision === 'approve' ? 'approved' : 'returned'
      return [...fly(by), ...(event.pr ? [/** @type {Act} */ ({ id, at, act: 'moon', task, pr: event.pr, what })] : [])]
    }
    default:
      return []
  }
}
