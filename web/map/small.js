// The small map: every planet as a dot, and a frame round what is seen now. A press on it goes there.

import { set, svg } from '../svg.js'

/** @import { camera, Point } from './camera.js' */
/** @import { Place } from './places.js' */

/** @param {ReturnType<typeof camera>} view */
export function small(view) {
  const dots = svg('g', {})
  const seen = svg('rect', { rx: 40, 'stroke-width': 16 })
  const drawing = svg('svg', { 'aria-hidden': 'true' }, svg('circle', { r: 80, class: 'map-dot-sun' }), dots, seen)
  /** @type {Point} */
  let reach = { x: 1, y: 1 }
  drawing.addEventListener('click', (event) => {
    const { x, y, width, height } = drawing.getBoundingClientRect()
    const across = ((event.clientX - x) / width) * 2 - 1
    const down = ((event.clientY - y) / height) * 2 - 1
    view.go({ x: across * reach.x, y: down * reach.y }, view.at.zoom)
  })
  return {
    drawing,
    /**
     * @param {{ place: Place, asks: number }[]} planets
     * @param {Point} size half of the map
     */
    update(planets, size) {
      reach = size
      set(drawing, { viewBox: `${-size.x} ${-size.y} ${2 * size.x} ${2 * size.y}` })
      dots.replaceChildren(
        ...planets.map(({ place: { x, y, radius }, asks }) =>
          svg('circle', { cx: x, cy: y, r: Math.round(radius * 0.74), class: asks ? 'map-dot-asks' : 'map-dot' }),
        ),
      )
    },
    frame() {
      const { at, half } = view
      const width = half.x / at.zoom
      const height = half.y / at.zoom
      set(seen, { x: at.x - width, y: at.y - height, width: 2 * width, height: 2 * height })
    },
  }
}
