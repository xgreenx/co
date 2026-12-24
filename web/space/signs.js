// The emblem of each member's role over it. It is fixed to its member and glides with it: behind the words, and behind the
// emblem of a nearer member.

import { el } from '../dom.js'
import { within } from '../map/camera.js'
import { sigil } from '../sigils.js'
import { MEMBER } from './look.js'

/** @import { Spot } from './members.js' */
/** @import { view } from './view.js' */

/** The side of an emblem, and from it to its member, px. */
const SIZE = 16
const NEXT = 3
/** The highest creature's upper part, in half lengths of a member. */
const TALL = 1.4
/** Up to the first half length, px, its member is too small to see and the emblem is in its place; from the second on it is
 * over it. */
const RISES = [1.5, 8]

/** @param {HTMLElement} layer */
export function signs(layer) {
  /** @type {Map<string, { element: HTMLElement, sign: string, rank: number, x: number, y: number }>} */
  const all = new Map()

  /**
   * Puts them where their members are in this picture, and answers how far the fastest one went since the last one, px.
   * @param {{ name: string, at: Spot, sign?: string, rests: boolean, close: number }[]} fliers
   * @param {ReturnType<typeof view>} V
   */
  return (fliers, V) => {
    const seen = fliers.flatMap(({ name, at, sign, rests, close }) => {
      const { x, y, deep, unit } = V.seen(at)
      const out = x < -SIZE || x > V.size.w + SIZE || y < -SIZE || y > V.size.h + 2 * SIZE
      if (sign === undefined || deep < V.eye.near || out) return []
      return [{ name, sign, rests, close, x, y, deep, px: MEMBER * unit }]
    })
    const shown = new Set()
    let fastest = 0
    for (const [rank, { name, sign, rests, close, x, y, px }] of seen.sort((a, b) => a.deep - b.deep).entries()) {
      let one = all.get(name)
      if (one?.sign !== sign) {
        const drawn = sigil(sign, SIZE)
        if (!drawn) continue
        one?.element.remove()
        one = { element: el('span', 'space-sign', drawn), sign, rank: -1, x, y }
        layer.append(one.element)
        all.set(name, one)
      }
      shown.add(name)
      fastest = Math.max(fastest, Math.hypot(x - one.x, y - one.y))
      Object.assign(one, { x, y })
      const over = within((px - RISES[0]) / (RISES[1] - RISES[0]), 0, 1) * (px * TALL + NEXT + SIZE / 2)
      // Not rounded: a step of its own beside its member's would show.
      one.element.style.transform = `translate(${x - SIZE / 2}px, ${y - over - SIZE / 2}px)`
      one.element.classList.toggle('space-rests', rests)
      one.element.classList.toggle('space-asking', close > 0)
      if (one.rank === rank) continue
      one.rank = rank
      one.element.style.zIndex = `${-1 - rank}`
    }
    for (const [name, { element }] of all) {
      if (shown.has(name)) continue
      element.remove()
      all.delete(name)
    }
    return fastest
  }
}
