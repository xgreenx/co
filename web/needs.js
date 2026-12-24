// What waits on the owner, by the cards that show it.

import { missing, waiting } from './waiting.js'

/** @import { Parts, Stand } from './answers.js' */
/** @import { buttons } from './press.js' */
/** @import { ways } from './say/ways.js' */
/** @import { Wait } from './waiting.js' */

/** Whether nothing is left to do for the owner. @param {Stand | null | undefined} stand */
const settled = (stand) => !!stand && ['listed', 'pressed', 'done'].includes(stand.is)

/**
 * Whether one still waits: neither answered nor pressed. Before the buttons and the forms are there, the list alone knows.
 * @param {ReturnType<typeof buttons>} [acts]
 * @param {ReturnType<typeof ways>} [says]
 */
export const opens = (acts, says) => (/** @type {Wait} */ wait) =>
  !(says ? says.answered(wait) : wait.answered) &&
  !(wait.n !== undefined && settled(acts ? acts.stand(wait.n) : wait.stand))

/** The last card, for what belongs to no task that the page shows. */
export const REST = ''

/** Whether it belongs to no task that the page shows. @param {Parts} parts */
export function loose({ tasks }) {
  const known = new Set(tasks?.tasks.map(({ id }) => id))
  return (/** @type {Wait} */ { task }) => !task || !known.has(task)
}

/**
 * The tasks that wait, in the order of his list, then the rest, where something is in it.
 * @param {Parts} parts
 * @param {(wait: Wait) => boolean} open
 */
export function stops(parts, open) {
  const all = waiting(parts.waits).filter(open)
  const apart = loose(parts)
  const tasks = new Set(all.flatMap((wait) => (wait.task && !apart(wait) ? [wait.task] : [])))
  return [...tasks, ...(all.some(apart) || missing(parts.waits).length ? [REST] : [])]
}
