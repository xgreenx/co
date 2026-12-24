// The arrows at the edge of the map: how much lies outside on each side, what waits on the owner first.

import { el } from '../dom.js'
import { within } from './camera.js'
import { svg } from '../svg.js'

/** @import { camera } from './camera.js' */
/** @import { Place } from './places.js' */

const GAP = 6
const SIDES = /** @type {const} */ ([
  ['left', 180],
  ['right', 0],
  ['up', -90],
  ['down', 90],
])

/**
 * @param {HTMLElement} sky
 * @param {ReturnType<typeof camera>} view
 * @param {HTMLElement[]} beside what stands over the page: no arrow lies under it
 */
export function edges(sky, view, beside) {
  const arrows = SIDES.map(([side, turn]) => {
    const waits = el('span', '')
    const more = el('span', 'quiet')
    const head = svg('svg', { viewBox: '0 0 10 10', 'aria-hidden': 'true' })
    head.append(svg('path', { d: 'M0 1L10 5L0 9Z', transform: `rotate(${turn} 5 5)` }))
    const inside = side === 'right' ? [waits, more, head] : [head, waits, more]
    const button = el('button', `map-edge map-${side}`, ...inside)
    button.type = 'button'
    button.hidden = true
    const arrow = { side, button, waits, more, goal: /** @type {Place | undefined} */ (undefined) }
    button.addEventListener('click', () => arrow.goal && view.go(arrow.goal))
    return arrow
  })

  /**
   * The nearest height at which a button of this size lies under nothing and stands whole on the page.
   * @param {number} x @param {number} y @param {number} width @param {number} height
   */
  function clear(x, y, width, height) {
    const from = sky.parentElement?.getBoundingClientRect()
    if (!from) return y
    for (const one of beside) {
      const box = one.getBoundingClientRect()
      const [left, right, top, bottom] = [box.left - from.left - GAP, box.right - from.left + GAP, box.top - from.top - GAP, box.bottom - from.top + GAP]
      if (!box.width || x > right || x + width < left || y > bottom || y + height < top) continue
      const above = y + height / 2 < (top + bottom) / 2 ? top >= height : bottom + height > from.height
      y = above ? top - height : bottom
    }
    return y
  }

  return {
    buttons: arrows.map(({ button }) => button),
    /** @param {{ place: Place, asks: number }[]} planets */
    draw(planets) {
      const { half } = view
      const outside = planets
        .map(({ place, asks }) => {
          const { x, y } = view.onScreen(place)
          return { place, asks, x: x - half.x, y: y - half.y }
        })
        .filter(({ x, y }) => Math.abs(x) >= half.x || Math.abs(y) >= half.y)
        .map((one) => {
          const flat = Math.abs(one.x) / half.x > Math.abs(one.y) / half.y
          return { ...one, side: flat ? (one.x < 0 ? 'left' : 'right') : one.y < 0 ? 'up' : 'down' }
        })
      for (const arrow of arrows) {
        const { side, button, waits, more } = arrow
        const all = outside.filter((one) => one.side === side)
        button.hidden = !all.length
        if (!all.length) continue
        const asking = all.filter(({ asks }) => asks)
        const asks = asking.reduce((sum, one) => sum + one.asks, 0)
        const shown = asks ? asking : all
        const others = asks ? all.length - asking.length : 0
        arrow.goal = shown.reduce((a, b) => (Math.hypot(b.x, b.y) < Math.hypot(a.x, a.y) ? b : a)).place
        button.classList.toggle('map-asks', asks > 0)
        waits.textContent = asks ? `${asks} ${asks === 1 ? 'waits' : 'wait'} on you` : tasks(all.length)
        more.textContent = others ? `and ${others === 1 ? '1 more task' : `${others} more tasks`}` : ''
        // It stands in the frame round the sky, where the way to its planets crosses it, so it covers none.
        const frame = { x: sky.offsetLeft, y: sky.offsetTop }
        const { offsetWidth: width, offsetHeight: height } = button
        const across = side === 'up' || side === 'down'
        const crossing = shown.map(({ x, y }) => (across ? (x * half.y) / Math.abs(y) : (y * half.x) / Math.abs(x)))
        const middle = crossing.reduce((sum, one) => sum + one, 0) / crossing.length
        const along = across
          ? frame.x + within(half.x + middle - width / 2, 0, 2 * half.x - width)
          : frame.y + within(half.y + middle - height / 2, 0, 2 * half.y - height)
        const beyond = side === 'right' ? frame.x + 2 * half.x : side === 'down' ? frame.y + 2 * half.y : 0
        const x = across ? along : beyond + (frame.x - width) / 2
        const y = across ? beyond + (frame.y - height) / 2 : along
        button.style.transform = `translate(${Math.round(x)}px, ${Math.round(clear(x, y, width, height))}px)`
      }
    },
  }
}

/** @param {number} count */
const tasks = (count) => (count === 1 ? '1 task' : `${count} tasks`)
