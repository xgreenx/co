// The tasks that wait on the owner, one card after another: a button at the edge with their number, and the bar under a
// card that leads to the next one and back.

import { el } from './dom.js'
import { settled } from './press.js'
import { waiting } from './waiting.js'

/** @import { Parts } from './answers.js' */
/** @import { buttons } from './press.js' */
/** @import { forms } from './say/say.js' */
/** @import { Wait } from './waiting.js' */

/**
 * Whether one still waits: neither answered nor pressed.
 * @param {ReturnType<typeof buttons>} acts
 * @param {ReturnType<typeof forms>} says
 */
export const opens = (acts, says) => (/** @type {Wait} */ wait) =>
  !says.answered(wait) && !(wait.n !== undefined && settled(acts.stand(wait.n)))

/**
 * The tasks that wait, in the order of his list, and how many questions belong to none.
 * @param {Parts} parts
 * @param {(wait: Wait) => boolean} open
 */
export function needing({ waits, tasks }, open) {
  const all = waiting(waits).filter(open)
  const known = new Set(tasks?.tasks.map(({ id }) => id))
  const ids = [...new Set(all.flatMap(({ task }) => (task && known.has(task) ? [task] : [])))]
  return { ids, loose: all.filter(({ task }) => !task || !known.has(task)).length }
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
  let ids = []
  let at = ''
  /** @param {number} step */
  const to = (step) => ids[(ids.indexOf(at) + step + ids.length) % ids.length]
  const words = el('p', '')
  words.role = 'status'
  const back = arrow('The one before', '‹', () => go(to(-1)))
  const next = arrow('The next one', '›', () => go(to(1)))
  const place = el('nav', 'walk', back, words, next)
  place.ariaLabel = 'What waits for you'
  place.hidden = true
  return {
    place,
    /** @param {string[]} waiting the tasks that wait @param {string} here the task whose card stands */
    show(waiting, here) {
      // One that was answered just now keeps its place until its card is gone.
      const before = ids.indexOf(at)
      ids = waiting.includes(here) ? waiting : waiting.toSpliced(here === at && before >= 0 ? before : 0, 0, here)
      at = here
      words.textContent = waiting.includes(here) ? `${ids.indexOf(here) + 1} of ${ids.length} waiting for you` : waiting.length ? `Done, ${waiting.length} to go` : 'Done'
      back.disabled = next.disabled = ids.length < 2
      place.hidden = false
    },
    /** The one after the card that stands, if another waits. */
    after: () => (ids.length > 1 ? to(1) : undefined),
    hide() {
      place.hidden = true
      ids = []
      at = ''
    },
  }
}

/** What stands after the last one. @param {number} loose @param {() => void} close */
export function nothing(loose, close) {
  const title = el('h2', '', 'Nothing waits for you.')
  title.id = 'card-title'
  const done = el('button', 'button', 'Close')
  done.type = 'button'
  done.addEventListener('click', close)
  const rest = el('a', '', `${loose} more without a task in your list`)
  rest.href = '#waits'
  return el('div', 'nothing', title, ...(loose ? [el('p', '', rest)] : []), done)
}
