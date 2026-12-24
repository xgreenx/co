// A red mark beside a planet: a plate that beats where something waits on the owner, a bare one where the task is blocked.

import { el } from '../dom.js'
import { within } from '../map/camera.js'

/** @import { Task } from '../answers.js' */
/** @import { Thing } from './hands.js' */
/** @import { Title } from './titles.js' */

/** @typedef {{ task: Task, asks: number, mark: HTMLElement }} Marked */

/** The side of a mark, px. */
const SIZE = 22
/** The least way from a planet's middle to its mark, px each way, and the gap between them. */
const LEAST = 5
const GAP = 3
/** Seconds from beat to beat, and how much the plate grows. */
const BEAT = 1.8
const GROWS = 0.2

export function mark() {
  const one = el('i', 'space-mark space-unseen', '!')
  one.role = 'img'
  return one
}

/** Whether a mark stands beside the task's planet, and which. @param {Marked} of */
export function marked({ task, asks, mark }) {
  mark.ariaLabel = asks ? 'Waits on you' : 'Blocked'
  mark.hidden = !asks && !task.blockers.length
  mark.classList.toggle('space-asks', !!asks)
}

/** From a planet's middle to where its mark begins, px each way. @param {Thing} one */
const out = ({ px }) => Math.max(LEAST, px * Math.SQRT1_2) + GAP

/** And to where words clear it. @param {Thing & Marked} one */
export const past = (one) => (one.mark.hidden ? 0 : out(one) + SIZE + 1)

/**
 * Where the marks in the picture stand: at their planet's upper right, so near that each is no other's.
 * @param {(Thing & Marked)[]} all @param {(one: Thing) => boolean} inside
 * @param {{ right: number, top: number }} view the edges that the mark of a planet in the picture stays within
 * @returns {Title[]}
 */
export const spots = (all, inside, { right, top }) =>
  all
    .filter(({ mark }) => !mark.hidden)
    .map((one) => {
      const at = { x: within(one.x + out(one), 0, right - SIZE), y: within(one.y - out(one), top + SIZE, Infinity), up: 1, side: 1 }
      return { element: one.mark, spots: inside(one) ? [at] : [], always: true }
    })

/** Goes with the pictures of the space, so it asks for none of its own. @param {Marked[]} all @param {number} seconds */
export function beat(all, seconds) {
  const size = 1 + GROWS * Math.max(0, Math.sin((seconds / BEAT) * 2 * Math.PI))
  for (const { asks, mark } of all) if (asks) mark.style.setProperty('--beat', size.toFixed(2))
}
