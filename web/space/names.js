// The name of each member seen large enough.

import { el } from '../dom.js'
import { nameOf } from '../named.js'
import { MEMBER } from './look.js'

/** @import { Spot } from './members.js' */
/** @import { Title } from './titles.js' */
/** @import { view } from './view.js' */

/** From this half length on the screen a member has its name, px. */
const NAMED = 14

/** @typedef {{ name: string, at: Spot, reach: number }} Named reach: how far below its place it reaches on the screen */

/** @param {HTMLElement} layer */
export function names(layer) {
  /** @type {Map<string, HTMLElement>} */
  const words = new Map()

  /** @param {Named[]} fliers @param {ReturnType<typeof view>} V @returns {Title[]} */
  return (fliers, V) => {
    const titles = fliers.flatMap(({ name, at, reach }) => {
      const { x, y, deep, unit } = V.seen(at)
      const px = MEMBER * unit
      if (deep < V.eye.near || px < NAMED || x < V.room.left || x > V.size.w - V.room.right || y < 0 || y > V.size.h) return []
      const element = words.get(name) ?? el('span', 'space-name', nameOf(name))
      if (!words.has(name)) layer.append(element)
      words.set(name, element)
      const spots = [{ x, y: y + reach * unit + 2, up: 0, side: 0 }, { x, y: y - px * 0.8 - 2, up: 1, side: 0 }]
      return [{ element, spots }]
    })
    const shown = new Set(titles.map(({ element }) => element))
    for (const [name, element] of words) {
      if (shown.has(element)) continue
      element.remove()
      words.delete(name)
    }
    return titles
  }
}
