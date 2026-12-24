// The names under the planets while these are too small to hold them: they keep their size at every zoom, and one that
// finds no free place is not shown. A voice has the name from the planet itself.

import { called, el } from '../dom.js'
import { titles } from '../space/titles.js'

/** @import { Task } from '../answers.js' */
/** @import { Box, Title } from '../space/titles.js' */
/** @import { camera } from './camera.js' */
/** @import { Place } from './places.js' */

const GAP = 3
/** How far a name under or over its planet may stand to a side of it, for one near the edge. */
const ASIDE = [0, 0.2, -0.2, 0.4, -0.4]
/** The sign of what waits, on the rim of its planet, in the map's own size. */
const SIGN = 48
/** How far a wall round the sky reaches out of it. */
const WALL = 1e5

/** @param {ReturnType<typeof camera>} view @param {(task: string) => void} open */
export function labels(view, open) {
  const layer = el('div', 'map-labels')
  layer.ariaHidden = 'true'
  /** @type {Map<string, HTMLElement>} */
  const all = new Map()
  const put = titles('map-unseen')

  /** @param {string} id */
  function make(id) {
    const label = el('span', 'map-label')
    label.addEventListener('click', () => open(id))
    all.set(id, label)
    layer.append(label)
    return label
  }

  return {
    layer,
    /** @param {Task[]} tasks */
    update(tasks) {
      const ids = new Set(tasks.map(({ id }) => id))
      for (const [id, label] of all) {
        if (ids.has(id)) continue
        label.remove()
        all.delete(id)
      }
      for (const task of tasks) (all.get(task.id) ?? make(task.id)).textContent = called(task)
    },
    /**
     * What waits on the owner has its name first, then what is nearest to the middle.
     * @param {{ id: string, place: Place, asks: number }[]} planets
     * @param {number} sun the radius of the sun
     * @param {Box[]} covered what lies over the map
     */
    draw(planets, sun, covered) {
      const { half, at } = view
      const [w, h] = [2 * half.x, 2 * half.y]
      const walls = [
        { x: -WALL, y: -WALL, right: 0, bottom: WALL },
        { x: w, y: -WALL, right: WALL, bottom: WALL },
        { x: -WALL, y: -WALL, right: WALL, bottom: 0 },
        { x: -WALL, y: h, right: WALL, bottom: WALL },
      ]
      const round = planets.map(({ id, place, asks }) => ({ id, asks, ...view.onScreen(place), r: place.radius * at.zoom }))
      const signs = round.flatMap(({ asks, x, y, r }) => (asks ? [{ x: x + r * Math.SQRT1_2, y: y - r * Math.SQRT1_2, r: SIGN * at.zoom }] : []))
      const discs = [...round, ...signs, { ...view.onScreen({ x: 0, y: 0 }), r: sun * at.zoom }]
      /** @type {Title[]} */
      const names = round
        .toSorted((a, b) => Number(!!b.asks) - Number(!!a.asks) || Math.hypot(a.x - half.x, a.y - half.y) - Math.hypot(b.x - half.x, b.y - half.y))
        .flatMap(({ id, x, y, r }) => {
          const element = all.get(id)
          const off = r + GAP
          const seen = x > 0 && y > 0 && x < w && y < h
          const spots = [
            ...ASIDE.map((side) => ({ x, y: y + off, up: 0, side })),
            ...ASIDE.map((side) => ({ x, y: y - off, up: 1, side })),
            { x: x + off, y, up: 0.5, side: 1 },
            { x: x - off, y, up: 0.5, side: -1 },
          ]
          return element ? [{ element, discs, spots: seen ? spots : [] }] : []
        })
      put(names, [...walls, ...covered])
    },
  }
}
