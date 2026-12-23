// Where the viewer stands and how he flies: a point of the plane, a distance, a turn and a slant. What he is near to,
// he travels with.

import { PerspectiveCamera, Plane, Raycaster, Vector2, Vector3 } from '../three/three.js'
import { within } from '../map/camera.js'

/** @typedef {{ x: number, z: number }} Spot a point of the plane */

const LOW = Math.PI / 6
const HIGH = 1.5
const USUAL = { turn: 0, slant: 0.92 }
const ANGLE = 32
const HALF = Math.tan((ANGLE * Math.PI) / 360)
/** How far out a flight goes on its way, and how many widths of the view it covers in a second. */
const BEND = 1.25
const SPEED = 1.5
const SHORTEST_MS = 500
const LONGEST_MS = 2600
/** How fast a zoom follows the wheel. */
const SOFT = 11
/** A thing under the wheel comes to the middle a little faster than it grows. */
const DRAWN_IN = 1.45

export function view() {
  const eye = new PerspectiveCamera(ANGLE, 1, 1, 40_000)
  const at = { x: 0, z: 0, far: 2000, ...USUAL }
  const size = { w: 1, h: 1 }
  const limit = { reach: 1000, far: 8000 }
  const ray = new Raycaster()
  const ground = new Plane(new Vector3(0, 1, 0), 0)
  const point = new Vector2()
  const v = new Vector3()
  /** @type {{ to: Spot, at: Spot } | undefined} what he travels with, and where it was in the last picture */
  let company
  /** @type {((now: number) => boolean) | undefined} a flight; it says whether it goes on */
  let flight
  /** @type {{ goal: number, x: number, y: number, to: Spot | null } | undefined} */
  let zoom

  function place() {
    at.slant = within(at.slant, LOW, HIGH)
    at.far = Math.min(at.far, limit.far)
    const out = Math.hypot(at.x, at.z) / limit.reach
    if (out > 1) {
      at.x /= out
      at.z /= out
    }
    const near = at.far * 0.04
    if (Math.abs(near / eye.near - 1) > 0.2) {
      eye.near = near
      eye.updateProjectionMatrix()
    }
    const flat = at.far * Math.cos(at.slant)
    eye.position.set(at.x + flat * Math.sin(at.turn), at.far * Math.sin(at.slant), at.z + flat * Math.cos(at.turn))
    eye.lookAt(at.x, 0, at.z)
    eye.updateMatrixWorld()
  }

  /** The ray through a point of the screen. @param {number} x @param {number} y */
  function aim(x, y) {
    ray.setFromCamera(point.set((x / size.w) * 2 - 1, 1 - (y / size.h) * 2), eye)
    return ray.ray
  }

  /** The point of the plane under a point of the screen. @param {number} x @param {number} y @returns {Spot | null} */
  function under(x, y) {
    const hit = aim(x, y).intersectPlane(ground, v)
    return hit && { x: hit.x, z: hit.z }
  }

  /** Keeps a point of the plane under a point of the screen. @param {Spot | null} from @param {number} x @param {number} y */
  function drag(from, x, y) {
    const to = under(x, y)
    if (!from || !to) return
    at.x += from.x - to.x
    at.z += from.z - to.z
    place()
  }

  /** @param {number} dt seconds */
  function zoomed(dt) {
    if (!zoom) return
    const { goal, x, y, to } = zoom
    const factor = (at.far / goal) ** (1 - Math.exp(-dt * SOFT))
    const held = under(x, y)
    at.far /= factor
    if (to) {
      const left = factor ** -DRAWN_IN
      at.x = to.x + (at.x - to.x) * left
      at.z = to.z + (at.z - to.z) * left
    } else {
      place()
      drag(held, x, y)
    }
    if (Math.abs(at.far / goal - 1) < 0.002) zoom = undefined
  }

  return {
    eye,
    at,
    size,
    limit,
    aim,
    under,
    drag,
    /** @param {number} w @param {number} h */
    resize(w, h) {
      size.w = w
      size.h = h
      eye.aspect = w / h
      eye.updateProjectionMatrix()
      place()
    },
    /** Where a point of the space is on the screen, how deep, and how many px a unit has there. @param {{ x: number, y: number, z: number }} spot */
    seen(spot) {
      v.set(spot.x, spot.y, spot.z).applyMatrix4(eye.matrixWorldInverse)
      const unit = size.h / 2 / HALF / Math.abs(v.z)
      return { x: size.w / 2 + v.x * unit, y: size.h / 2 - v.y * unit, deep: -v.z, unit }
    },
    /** From how far a ball of that radius has that many px. @param {number} radius @param {number} px */
    from: (radius, px) => (radius * size.h) / 2 / HALF / px,
    /** From how far a circle of that radius round the sun is seen whole. @param {number} radius */
    whole: (radius) => radius * (Math.max(size.h / size.w, Math.sin(USUAL.slant) * 1.06) / HALF + 0.35),
    /** He travels with this from now on; nothing jumps. @param {Spot | null} to its place, which its owner keeps up to date */
    follow(to) {
      if (to !== (company?.to ?? null)) company = to ? { to, at: { x: to.x, z: to.z } } : undefined
    },
    /** @param {number} turned @param {number} tipped */
    turn(turned, tipped) {
      at.turn -= turned
      at.slant += tipped
      place()
    },
    /**
     * Closer or farther, softly, round a point of the screen or round a thing.
     * @param {number} factor
     * @param {{ x: number, y: number, to: Spot | null, least: number }} round least: the shortest distance
     */
    zoom(factor, { x, y, to, least }) {
      flight = undefined
      const wish = (zoom?.goal ?? at.far) / factor
      const goal = factor > 1 ? Math.max(wish, Math.min(least, at.far)) : Math.min(wish, limit.far)
      zoom = { goal, x, y, to: factor > 1 ? to : null }
    },
    /**
     * Flies in one smooth curve: out first when the way is long, then down.
     * @param {Spot | null} to what the flight ends at, none for the sun
     * @param {{ x?: number, z?: number, far: number, usual?: boolean, still: boolean }} goal seen from there
     */
    fly(to, { x = 0, z = 0, far, usual = false, still }) {
      zoom = undefined
      flight = undefined
      this.follow(to)
      const middle = to ?? { x: 0, z: 0 }
      const from = { x: at.x - middle.x, z: at.z - middle.z, far: at.far, turn: at.turn, slant: at.slant }
      const round = 2 * Math.PI
      const end = usual
        ? { x, z, far, turn: Math.round(at.turn / round) * round, slant: USUAL.slant }
        : { x, z, far, turn: at.turn, slant: at.slant }
      if (still) {
        Object.assign(at, end, { x: middle.x + x, z: middle.z + z })
        return place()
      }
      const { long, path } = curve(from.far, far, Math.hypot(x - from.x, z - from.z))
      const ms = within((long / SPEED) * 1000, SHORTEST_MS, LONGEST_MS)
      let start = 0
      flight = (now) => {
        start ||= now
        const run = within((now - start) / ms, 0, 1)
        const eased = run ** 3 * (run * (6 * run - 15) + 10)
        const { share, wide } = run < 1 ? path(eased * long) : { share: 1, wide: far }
        at.x = middle.x + from.x + (x - from.x) * share
        at.z = middle.z + from.z + (z - from.z) * share
        at.far = wide
        at.turn = from.turn + (end.turn - from.turn) * eased
        at.slant = from.slant + (end.slant - from.slant) * eased
        return run < 1
      }
    },
    stop() {
      flight = undefined
      zoom = undefined
    },
    /** One picture on. @param {number} now @param {number} dt seconds @returns {boolean} whether it still moves by itself */
    step(now, dt) {
      if (company) {
        const { to, at: was } = company
        at.x += to.x - was.x
        at.z += to.z - was.z
        company.at = { x: to.x, z: to.z }
      }
      if (flight && !flight(now)) flight = undefined
      zoomed(dt)
      place()
      return !!(flight || zoom)
    },
  }
}

/**
 * The shortest way through place and distance together: J. van Wijk and W. Nuij, "Smooth and efficient zooming and
 * panning", 2003.
 * @param {number} from the distance at the start
 * @param {number} to and at the end
 * @param {number} way between the two places
 * @returns {{ long: number, path: (run: number) => { share: number, wide: number } }}
 */
function curve(from, to, way) {
  if (way < from * 1e-3) {
    const long = Math.abs(Math.log(to / from)) / BEND
    return { long, path: (run) => ({ share: long ? run / long : 1, wide: from * (to / from) ** (long ? run / long : 1) }) }
  }
  const bend = BEND * BEND
  /** @param {number} far @param {1 | -1} side */
  const angle = (far, side) => -Math.asinh((to * to - from * from + side * bend * bend * way * way) / (2 * far * bend * way))
  const start = angle(from, 1)
  const long = (angle(to, -1) - start) / BEND
  return {
    long,
    path: (run) => ({
      share: ((from / bend) * (Math.cosh(start) * Math.tanh(BEND * run + start) - Math.sinh(start))) / way,
      wide: (from * Math.cosh(start)) / Math.cosh(BEND * run + start),
    }),
  }
}
