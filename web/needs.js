// What waits on the owner, one card after another: the stops of that walk, and the bar under a card that leads to the
// next one and back.

import { el } from './dom.js'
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

/** The last stop, for what belongs to no task that the page shows. */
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

/** @param {string} label @param {string} sign @param {() => void} press */
function arrow(label, sign, press) {
  const made = el('button', 'button', sign)
  made.type = 'button'
  made.ariaLabel = label
  made.addEventListener('click', press)
  return made
}

/** The bar under a card. @param {(to: string) => void} go */
export function walk(go) {
  /** @type {string[]} */
  let all = []
  let at = REST
  /** @param {number} step */
  const to = (step) => all[(all.indexOf(at) + step + all.length) % all.length]
  const words = el('p', '')
  words.role = 'status'
  const back = arrow('The one before', '‹', () => go(to(-1)))
  const next = arrow('The next one', '›', () => go(to(1)))
  const place = el('nav', 'walk', back, words, next)
  place.ariaLabel = 'What waits for you'
  place.hidden = true
  return {
    place,
    /** @param {string[]} left the stops where something waits @param {string} here the one that stands */
    show(left, here) {
      // One that was answered just now keeps its place until its card is gone.
      const before = here === at ? Math.max(0, all.indexOf(at)) : 0
      const waits = left.includes(here)
      all = waits ? left : left.toSpliced(before, 0, here)
      at = here
      const tasks = left.filter((one) => one !== REST)
      words.textContent = !waits ? 'Done' : here === REST ? 'Without a task' : `Task ${tasks.indexOf(here) + 1} of ${tasks.length}`
      back.disabled = next.disabled = all.length < 2
      place.hidden = false
    },
    /** The one after the card that stands, if another waits. */
    after: () => (all.length > 1 ? to(1) : undefined),
    hide() {
      place.hidden = true
      all = []
      at = REST
    },
  }
}
