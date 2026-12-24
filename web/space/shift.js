// A planet in the hand: past a clear distance it comes along, and the orbit where it can be let go lights up.

import { called } from '../dom.js'
import { ORBITS } from '../orbits.js'
import { Vector3 } from '../three/three.js'

/** @import { Orbit, Task } from '../answers.js' */
/** @import { Thing } from './hands.js' */
/** @import { line, Point } from './line.js' */
/** @import { Hold, Planet } from './pull.js' */
/** @import { view } from './view.js' */

/** @typedef {(task: Task, to: Orbit) => Promise<boolean>} Move whether its form could open */

/** So far the hand only stretches it, px, and in its own radii. */
const CLEAR = { mouse: 48, touch: 32 }
const CLEAR_RADII = 1.3
/** So many times further out than the last orbit it is let go on none. */
const OUTSIDE = 1.3
const DOTS = 96
const SVG = 'http://www.w3.org/2000/svg'

/**
 * @param {HTMLElement} sky
 * @param {ReturnType<typeof view>} V
 * @param {ReturnType<typeof line>} words
 * @param {() => Planet[]} planets
 * @param {() => number[]} radii how far each orbit is from the sun
 * @param {Move} [move] without it no planet can be taken
 */
export function shift(sky, V, words, planets, radii, move) {
  const light = document.createElementNS(SVG, 'svg')
  light.classList.add('space-lit')
  const ring = document.createElementNS(SVG, 'path')
  light.append(ring)
  // Over the picture, under every word.
  sky.querySelector('canvas')?.after(light)
  const spot = new Vector3()

  /** The number of the orbit nearest to a place; none far outside. @param {number} far from the sun */
  function nearest(far) {
    const rings = radii().slice(0, ORBITS.length)
    if (far > Math.max(...rings) * OUTSIDE) return undefined
    const away = rings.map((ring) => (ring ? Math.abs(ring - far) : Infinity))
    return away.indexOf(Math.min(...away))
  }

  /** @param {number | undefined} orbit */
  function lit(orbit) {
    const radius = orbit === undefined ? 0 : radii()[orbit]
    if (!radius) return ring.removeAttribute('d')
    const dots = Array.from({ length: DOTS + 1 }, (_, i) => {
      const turn = (i / DOTS) * 2 * Math.PI
      return V.seen(spot.set(Math.cos(turn) * radius, 0, Math.sin(turn) * radius))
    })
    // What lies behind the viewer is left out.
    const ahead = dots.map(({ deep }) => deep > V.eye.near)
    ring.setAttribute('d', dots.flatMap(({ x, y }, i) => (ahead[i] ? [`${ahead[i - 1] ? 'L' : 'M'}${x.toFixed(1)} ${y.toFixed(1)}`] : [])).join(''))
  }

  return {
    /** @param {Thing | null} thing */
    find: (thing) => (move ? planets().find((one) => one === thing) : undefined),
    /** @param {Planet} planet @param {Point} from @param {boolean} touch @returns {Hold} */
    take(planet, from, touch) {
      let q = from
      let along = false
      /** @type {number | undefined} */
      let to
      function follow() {
        if (!along) return
        const at = V.under(q.x, q.y)
        if (at) planet.touch?.hold(spot.set(at.x, 0, at.z).sub(planet.at))
        to = at ? nearest(Math.hypot(at.x, at.z)) : undefined
        const goal = to === undefined ? undefined : ORBITS[to]
        const name = called(planet.task)
        lit(to)
        words.say(!goal ? `${name}: let go on an orbit` : goal[0] === planet.task.orbit ? `${name} stays on ${goal[1]}` : `Move ${name} to ${goal[1]}`, q, touch)
      }
      if (touch) words.say(`${called(planet.task)}: pull it to an orbit`, from, touch)
      return {
        planet,
        move(now) {
          q = now
          along ||= Math.hypot(q.x - from.x, q.y - from.y) > Math.max(CLEAR[touch ? 'touch' : 'mouse'], planet.px * CLEAR_RADII)
          follow()
          return along
        },
        // The planet goes on along its orbit, and the view may turn.
        frame: follow,
        hides: () => (along ? [planet.title, planet.mark] : []),
        end() {
          lit(undefined)
          const orbit = along && to !== undefined ? ORBITS[to][0] : undefined
          return orbit && orbit !== planet.task.orbit && move ? () => move(planet.task, orbit) : undefined
        },
        drop: (thing) => thing === planet,
      }
    },
  }
}
