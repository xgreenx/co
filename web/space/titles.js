// The words over the space: HTML, so they stay sharp and keep their size at every depth. The first put wins its place;
// one that finds none is not seen, but the keyboard still reaches it.

import { within } from '../map/camera.js'

/**
 * @typedef {{ x: number, y: number, right: number, bottom: number }} Box
 * @typedef {{ x: number, y: number, r: number }} Disc
 * @typedef {{ x: number, y: number, up: number, side: number }} Spot up: how much of the words stands above it;
 *   side: -1 left of it, 0 round it, 1 right of it
 * @typedef {{ element: HTMLElement, spots: Spot[], discs?: Disc[], always?: boolean }} Title discs: balls that
 *   words must not cover; always: with no free place it stands at the first
 */

/** @param {string} [unseen] the class of words that find no place */
export function titles(unseen = 'space-unseen') {
  /** @type {WeakMap<HTMLElement, { said: string, w: number, h: number, seen?: boolean, side?: number, x?: number, y?: number }>} */
  const known = new WeakMap()

  /** @param {HTMLElement} element */
  function measured(element) {
    const said = element.textContent
    let one = known.get(element)
    if (one?.said !== said || !one.w) {
      one = { ...one, said, w: element.offsetWidth, h: element.offsetHeight }
      known.set(element, one)
    }
    return one
  }

  /**
   * @param {Title[]} all
   * @param {Box[]} covered what lies over the space
   * @param {number} [air] between two words, in pixels
   * @returns {Box[]} where words stand
   */
  return function place(all, covered, air = 0) {
    /** @type {Box[]} */
    const taken = []
    const sizes = all.map(({ element }) => measured(element))
    all.forEach(({ element, spots, discs = [], always = false }, i) => {
      const one = sizes[i]
      const boxes = spots.map(({ x, y, up, side }) => {
        const left = x + ((side - 1) * one.w) / 2
        const top = y - one.h * up
        return { x: left, y: top, right: left + one.w, bottom: top + one.h }
      })
      /** @param {Box | undefined} box */
      const fits = (box) => !!box && free(wide(box, air), taken) && free(box, covered) && discs.every((disc) => outside(box, disc))
      // It keeps its side while that stays free, so words do not jump about.
      const before = one.side ?? 0
      const first = always ? 0 : -1
      const side = fits(boxes[before]) ? before : boxes.findIndex(fits)
      const found = boxes[side < 0 ? first : side]
      one.side = found && Math.max(side, 0)
      if (one.seen !== !!found) {
        one.seen = !!found
        element.classList.toggle(unseen, !found)
      }
      if (!found) return
      taken.push(found)
      const x = Math.round(found.x * 4) / 4
      const y = Math.round(found.y * 4) / 4
      if (x === one.x && y === one.y) return
      one.x = x
      one.y = y
      element.style.transform = `translate(${x}px, ${y}px)`
    })
    return taken
  }
}

/** @param {Box} box @param {number} by @returns {Box} */
const wide = ({ x, y, right, bottom }, by) => ({ x: x - by, y: y - by, right: right + by, bottom: bottom + by })

/** @param {Box} box @param {Box[]} others */
export const free = (box, others) =>
  others.every((other) => box.right < other.x || box.x > other.right || box.bottom < other.y || box.y > other.bottom)

/** @param {Box} box @param {Disc} disc */
const outside = (box, { x, y, r }) =>
  Math.hypot(within(x, box.x, box.right) - x, within(y, box.y, box.bottom) - y) > r
