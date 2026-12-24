// The orbits: a line for each, and its name where the line is seen and nothing lies on it. The orbit of what is on now
// keeps its name also where nothing is free, and where its line runs too near the edge for the whole of it.

import { el } from '../dom.js'
import { ORBITS } from '../orbits.js'
import { point } from './places.js'
import { svg, set } from '../svg.js'

/** @import { camera, Point } from './camera.js' */
/** @import { Places } from './places.js' */
/** @typedef {{ x: number, y: number, width: number, height: number }} Box from its middle, half as wide and high */

const TURN = Math.PI / 60
const ROUND = Math.PI / TURN
const GAP = 8
/** Up and to the right of the sun. */
const FIRST = -1.2

/** @param {ReturnType<typeof camera>} view */
export function names(view) {
  const lines = svg('g', {})
  const drawing = svg('svg', { class: 'map-ground', width: 1, height: 1, 'aria-hidden': 'true' }, lines)
  const layer = el('div', 'map-names')
  const orbits = [...ORBITS, /** @type {const} */ ([null, 'Not placed yet'])].map(([orbit, words]) => {
    const line = svg('ellipse', { class: orbit ? 'map-orbit' : 'map-orbit map-unplaced' })
    const name = el('div', orbit ? 'map-name' : 'map-name quiet')
    lines.append(line)
    layer.append(name)
    return { orbit, words, line, name, ring: 0, angle: FIRST, size: { width: 0, height: 0 } }
  })
  let wide = 1

  return {
    drawing,
    layer,
    /** @param {Places} places */
    update({ at, rings, wide: ratio }) {
      wide = ratio
      for (const one of orbits) {
        one.ring = rings.get(one.orbit) ?? 0
        set(one.line, { rx: one.ring * wide, ry: one.ring })
        const count = [...at.values()].filter((place) => place.orbit === one.orbit).length
        one.name.textContent = count ? `${one.words} · ${count}` : one.words
        one.name.hidden = false
        one.size = { width: one.name.offsetWidth / 2, height: one.name.offsetHeight / 2 }
      }
    },
    /**
     * @param {(Point & { radius: number })[]} round the sun and the planets, on the screen
     * @param {Box[]} covered what lies over the map
     * @param {boolean} must the innermost orbit has its name even where it covers a planet
     */
    draw(round, covered, must) {
      const taken = [...covered]
      for (const one of orbits) {
        const { width, height } = one.size
        const least = { x: width + GAP, y: height + GAP }
        const most = { x: 2 * view.half.x - least.x, y: 2 * view.half.y - least.y }
        /** @param {Point} point */
        const seen = ({ x, y }) =>
          x >= least.x &&
          y >= least.y &&
          x <= most.x &&
          y <= most.y &&
          taken.every(
            (box) => Math.abs(box.x - x) > box.width + width + GAP || Math.abs(box.y - y) > box.height + height + GAP,
          )
        /** How far the name stays from the sun and the planets there. @param {Point} point */
        const room = ({ x, y }) =>
          Math.min(
            ...round.map(
              (other) =>
                Math.hypot(Math.max(0, Math.abs(other.x - x) - width), Math.max(0, Math.abs(other.y - y) - height)) -
                other.radius,
            ),
          )
        /** The place inside the sky's edge, where the name still lies on its line. @template {Point} P @param {P} spot */
        const inward = (spot) => {
          const x = Math.max(least.x, Math.min(most.x, spot.x))
          const y = Math.max(least.y, Math.min(most.y, spot.y))
          return Math.abs(x - spot.x) < width && Math.abs(y - spot.y) < height ? { ...spot, x, y } : spot
        }
        const line = turns(one.angle).map((angle) => ({ angle, ...view.onScreen(point(angle, one.ring, wide)) }))
        const whole = line.filter(seen)
        const spots = whole.length || !must || one.orbit !== 'now' ? whole : line.map(inward).filter(seen)
        const found =
          spots.find((spot) => room(spot) > GAP / 2) ??
          (must && one.orbit === 'now' ? spots.sort((a, b) => room(b) - room(a))[0] : undefined)
        one.name.hidden = !found
        if (!found) continue
        one.angle = found.angle
        taken.push({ x: found.x, y: found.y, width, height })
        one.name.style.transform = `translate(${Math.round(found.x - width)}px, ${Math.round(found.y - height)}px)`
      }
    },
  }
}

/** Every direction, the nearest first. @param {number} from */
const turns = (from) =>
  Array.from({ length: 2 * ROUND }, (_, i) => from + (i % 2 ? 1 : -1) * Math.ceil(i / 2) * TURN)
