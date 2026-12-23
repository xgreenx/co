// The name of each member that he sees large enough.

import { el } from '../dom.js'
import { MEMBER } from './look.js'

/** @import { Flier } from './members.js' */
/** @import { Title } from './titles.js' */
/** @import { view } from './view.js' */

/** From this half length on the screen a member has its name, px. */
const NAMED = 14

/** @param {HTMLElement} layer */
export function names(layer) {
  /** @type {Map<string, HTMLElement>} */
  const words = new Map()

  /** @param {Flier[]} fliers @param {ReturnType<typeof view>} V @returns {Title[]} */
  return (fliers, V) => {
    const titles = fliers.flatMap(({ name, at }) => {
      const { x, y, deep, unit } = V.seen(at)
      const px = MEMBER * unit
      if (deep < V.eye.near || px < NAMED || x < 0 || x > V.size.w || y < 0 || y > V.size.h) return []
      const element = words.get(name) ?? el('span', 'space-name', name)
      if (!words.has(name)) layer.append(element)
      words.set(name, element)
      const round = px * 0.8 + 2
      return [{ element, spots: [{ x, y: y + round, up: 0, side: 0 }, { x, y: y - round, up: 1, side: 0 }] }]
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
