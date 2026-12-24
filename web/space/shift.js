// A planet pulled onto another orbit: past a clear distance it comes along with the hand, and the orbit it would go to lights up.

import { called, el } from '../dom.js'
import { ORBITS } from '../orbits.js'
import { Vector3 } from '../three/three.js'

/** @import { Orbit, Task } from '../answers.js' */
/** @import { Thing } from './hands.js' */
/** @import { view } from './view.js' */

/** @typedef {Thing & { task: Task }} Planet */
/** @typedef {(task: Task, to: Orbit) => Promise<boolean>} Move whether its form could open */

/** So far the hand only strokes and stretches it, px, and in its own radii. */
const CLEAR = { mouse: 48, touch: 32 }
const CLEAR_RADII = 1.3
/** Further out than the last orbit by this much it is on none. */
const OUTSIDE = 1.3
const OVER = { mouse: 34, touch: 72 }
const DOTS = 96
const TOLD_MS = 4000

/**
 * @param {HTMLElement} sky
 * @param {ReturnType<typeof view>} V
 * @param {Move} [move] without it no planet comes along
 */
export function shift(sky, V, move) {
  const words = el('span', 'space-carry')
  words.ariaLive = 'polite'
  const light = document.createElementNS('http://www.w3.org/2000/svg', 'svg')
  light.classList.add('space-lit')
  const way = document.createElementNS('http://www.w3.org/2000/svg', 'path')
  light.append(way)
  words.hidden = true
  light.style.display = 'none'
  sky.append(light, words)
  /** How far each orbit is from the sun. @type {number[]} */
  let rings = []
  /** @type {{ planet: Planet, from: { x: number, y: number }, q: { x: number, y: number }, touch: boolean, along: boolean, to: number } | undefined} */
  let held
  let telling = 0
  const spot = new Vector3()
  const by = new Vector3()

  /** @param {string} text @param {{ x: number, y: number }} q @param {boolean} touch */
  function say(text, { x, y }, touch) {
    clearTimeout(telling)
    words.textContent = text
    words.hidden = false
    const half = words.offsetWidth / 2 + 8
    const at = Math.min(Math.max(x, half), Math.max(V.size.w - half, half))
    words.style.transform = `translate(${at}px, ${Math.max(y - OVER[touch ? 'touch' : 'mouse'], 24)}px) translate(-50%, -50%)`
  }

  /** The orbit nearest to a place, by its number; -1 for none. @param {number} far from the sun */
  function nearest(far) {
    if (far > rings[ORBITS.length - 1] * OUTSIDE) return -1
    const away = rings.slice(0, ORBITS.length).map((ring) => Math.abs(ring - far))
    return away.indexOf(Math.min(...away))
  }

  /** @param {number} radius */
  function draw(radius) {
    const dots = Array.from({ length: DOTS }, (_, i) => {
      const turn = (i / DOTS) * 2 * Math.PI
      return V.seen(spot.set(Math.cos(turn) * radius, 0, Math.sin(turn) * radius))
    })
    // An orbit that goes past the viewer is drawn where it lies ahead.
    way.setAttribute('d', dots.map(({ x, y, deep }, i) => (deep > V.eye.near ? `${i && dots[i - 1].deep > V.eye.near ? 'L' : 'M'}${x.toFixed(1)} ${y.toFixed(1)}` : '')).join('') + (dots.every(({ deep }) => deep > V.eye.near) ? 'Z' : ''))
  }

  /** @param {boolean} [lets] */
  async function end(lets = false) {
    if (!held) return
    const { planet, q, touch, along, to } = held
    held = undefined
    words.hidden = true
    light.style.display = 'none'
    planet.touch?.free()
    const orbit = ORBITS[to]?.[0]
    if (!lets || !along || !move || !orbit || orbit === planet.task.orbit) return
    if (await move(planet.task, orbit)) return
    say('The form did not load. Load the page again', q, touch)
    telling = window.setTimeout(() => { words.hidden = true }, TOLD_MS)
  }

  /** The planet follows the hand over the plane of the orbits. */
  function follow() {
    if (!held?.along) return
    const { planet, q, touch } = held
    const at = V.under(q.x, q.y)
    if (!at) return
    planet.touch?.hold(by.set(at.x, 0, at.z).sub(planet.at))
    held.to = nearest(Math.hypot(at.x, at.z))
    const name = called(planet.task)
    const to = ORBITS[held.to]
    light.style.display = to ? '' : 'none'
    if (to) draw(rings[held.to])
    say(!to ? `${name}: let go on an orbit` : to[0] === planet.task.orbit ? `${name} stays on ${to[1]}` : `Move ${name} to ${to[1]}`, q, touch)
  }

  return {
    /** @param {number[]} radii by the orbit's number */
    orbits(radii) {
      rings = radii
    },
    /** @param {Thing} thing @returns {thing is Planet} */
    takes: (thing) => !!move && 'task' in thing,
    /** @param {Planet} planet @param {{ x: number, y: number }} from @param {boolean} touch */
    take(planet, from, touch) {
      held = { planet, from, q: from, touch, along: false, to: -1 }
      if (touch) say(`${called(planet.task)}: pull it to an orbit`, from, touch)
    },
    /** True once the planet comes along. @param {{ x: number, y: number }} q */
    move(q) {
      if (!held) return false
      const { from, planet, touch } = held
      held.q = q
      held.along ||= Math.hypot(q.x - from.x, q.y - from.y) > Math.max(CLEAR[touch ? 'touch' : 'mouse'], planet.px * CLEAR_RADII)
      follow()
      return held.along
    },
    frame: follow,
    end,
    busy: () => !!held,
    /** @param {Thing} thing */
    drop(thing) {
      if (held?.planet === thing) void end()
    },
    close: () => clearTimeout(telling),
  }
}
