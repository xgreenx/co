// Where the viewer stands and how he flies: a point of the space that he looks at, a distance, a turn and a slant, from
// below too. What he is near to, he travels with.

import { PerspectiveCamera, Plane, Raycaster, Vector2, Vector3 } from '../three/three.js'
import { within } from '../map/camera.js'

/** @typedef {{ x: number, y?: number, z: number }} Spot a point of the space, in the planets' plane without `y` */

const STEEPEST = 1.5
/** The point he looks at goes this many times as far from the sun as the outermost orbit, and half of that up and down. */
const ROOM = 3
/** Seen flat from the side, the plane under the hand would run away: it counts as at least this steep. */
const FLATTEST = 0.34
/** With a key held he covers this part of his distance in a second, and has that speed after so many seconds. */
const KEYS = 0.85
const LAG = 0.14
/** What a short tap of a key gives of that speed. */
const TAP = 0.6
const USUAL = { turn: 0, slant: 0.92 }
/** What lies over the view leaves at least this part of its height to the whole. */
const LEAST = 0.5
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
  const at = { x: 0, y: 0, z: 0, far: 2000, ...USUAL }
  const size = { w: 1, h: 1 }
  /** What a card covers at the left and at the right, px: the middle and the width of the view are those of the rest. */
  const room = { left: 0, right: 0 }
  const middle = () => (room.left + size.w - room.right) / 2
  const wide = () => size.w - room.left - room.right
  const lens = () => eye.setViewOffset(size.w, size.h, size.w / 2 - middle(), 0, size.w, size.h)
  const limit = { outer: 1000, far: 8000 }
  const ray = new Raycaster()
  const ground = new Plane(new Vector3(0, 1, 0), 0)
  const point = new Vector2()
  const v = new Vector3()
  /** To the right, up and ahead, 1 at full speed: what the keys ask for, and how he goes. */
  const wish = new Vector3()
  const speed = new Vector3()
  /** @type {{ to: Spot, at: Spot } | undefined} what he travels with, and where it was in the last picture */
  let company
  /** @type {((dt: number) => boolean) | undefined} a flight; it says whether it goes on */
  let flight
  /** @type {{ goal: number, x: number, y: number, to: Spot | null } | undefined} */
  let zoom

  function place() {
    at.slant = within(at.slant, -STEEPEST, STEEPEST)
    at.far = Math.min(at.far, limit.far)
    const room = limit.outer * ROOM
    at.y = within(at.y, -room / 2, room / 2)
    const out = Math.hypot(at.x, at.z) / room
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
    eye.position.set(at.x + flat * Math.sin(at.turn), at.y + at.far * Math.sin(at.slant), at.z + flat * Math.cos(at.turn))
    eye.lookAt(at.x, at.y, at.z)
    eye.updateMatrixWorld()
  }

  /** The ray through a point of the screen. @param {number} x @param {number} y */
  function aim(x, y) {
    ray.setFromCamera(point.set((x / size.w) * 2 - 1, 1 - (y / size.h) * 2), eye)
    return ray.ray
  }

  /** What lies under a point of the screen as high as the point he looks at; nothing far behind that. @param {number} x @param {number} y */
  function under(x, y) {
    ground.constant = -at.y
    const hit = aim(x, y).intersectPlane(ground, v)
    return hit && hit.distanceTo(eye.position) < at.far * 4 ? { x: hit.x, y: at.y, z: hit.z } : null
  }

  /** Over the plane, as he sees it. @param {number} right @param {number} ahead @param {number} [up] */
  function shift(right, ahead, up = 0) {
    const sin = Math.sin(at.turn)
    const cos = Math.cos(at.turn)
    at.x += cos * right - sin * ahead
    at.y += up
    at.z -= sin * right + cos * ahead
    place()
  }

  /** @param {number} dt seconds @returns {boolean} whether the keys still move him */
  function go(dt) {
    speed.lerp(wish, 1 - Math.exp(-dt / LAG))
    if (!wish.lengthSq() && speed.lengthSq() < 1e-4) speed.set(0, 0, 0)
    if (!speed.lengthSq()) return false
    const way = at.far * KEYS * dt
    shift(speed.x * way, speed.z * way, speed.y * way)
    return true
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
      at.y *= left
      at.z = to.z + (at.z - to.z) * left
    } else {
      place()
      const now = under(x, y)
      if (held && now) {
        at.x += held.x - now.x
        at.z += held.z - now.z
      }
    }
    if (Math.abs(at.far / goal - 1) < 0.002) zoom = undefined
  }

  return {
    eye,
    at,
    size,
    room,
    middle: () => ({ x: middle(), y: size.h / 2 }),
    wide,
    limit,
    aim,
    under,
    /** What lies under the hand stays under it. @param {number} right px @param {number} down px */
    pull(right, down) {
      const unit = (at.far * HALF * 2) / size.h
      const steep = Math.sin(at.slant)
      shift(-right * unit, (down * unit) / (Math.max(Math.abs(steep), FLATTEST) * (steep < 0 ? -1 : 1)))
    },
    /** The keys that are held; a new one moves him also when it is only tapped. @param {[number, number, number]} way @param {boolean} tapped */
    keys(way, tapped) {
      wish.fromArray(way).clampLength(0, 1)
      if (tapped) speed.lerp(wish, TAP)
    },
    /** @param {number} w @param {number} h */
    resize(w, h) {
      size.w = w
      size.h = h
      lens()
      place()
    },
    /**
     * A card covers another part.
     * @param {{ left: number, right: number }} covers
     * @param {boolean} held whether what he sees stays where it is, instead of going with the middle
     */
    cover({ left, right }, held) {
      const before = middle()
      Object.assign(room, { left, right })
      if (held) this.pull(before - middle(), 0)
      lens()
    },
    /** Where a point of the space is on the screen, how deep, and how many px a unit has there. @param {{ x: number, y: number, z: number }} spot */
    seen(spot) {
      v.set(spot.x, spot.y, spot.z).applyMatrix4(eye.matrixWorldInverse)
      const unit = size.h / 2 / HALF / Math.abs(v.z)
      return { x: middle() + v.x * unit, y: size.h / 2 - v.y * unit, deep: -v.z, unit }
    },
    /** From how far a ball of that radius has that many px. @param {number} radius @param {number} px */
    from: (radius, px) => (radius * size.h) / 2 / HALF / px,
    /**
     * From how far, and with what ahead of the sun in the middle, a circle of that radius is seen whole between what
     * lies over the top of the view and over its foot.
     * @param {number} radius @param {{ top: number, foot: number }} covered px
     */
    whole(radius, { top, foot }) {
      const steep = Math.sin(USUAL.slant)
      const share = Math.max((size.h - top - foot) / size.h, LEAST)
      const far = radius * (Math.max(size.h / wide(), (steep * 1.06) / share) / HALF + 0.35)
      return { far, z: radius * 0.1 - ((top - foot) * far * HALF) / size.h / steep }
    },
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
      // Else it would leave on its orbit while he comes.
      if (zoom.to) this.follow(to)
    },
    /**
     * Flies in one smooth curve: out first when the way is long, then down.
     * @param {Spot | null} to what the flight ends at, none for the sun
     * @param {{ x?: number, y?: number, z?: number, far: number, usual?: boolean, still: boolean, ms?: number }} goal seen from
     *   there; ms: how long it takes, else as long as the way is
     */
    fly(to, { x = 0, y = 0, z = 0, far, usual = false, still, ms }) {
      zoom = undefined
      flight = undefined
      wish.set(0, 0, 0)
      speed.set(0, 0, 0)
      this.follow(to)
      const middle = to ?? { x: 0, z: 0 }
      const from = { x: at.x - middle.x, y: at.y, z: at.z - middle.z, far: at.far, turn: at.turn, slant: at.slant }
      const round = 2 * Math.PI
      const end = usual
        ? { x, y, z, far, turn: Math.round(at.turn / round) * round, slant: USUAL.slant }
        : { x, y, z, far, turn: at.turn, slant: at.slant }
      if (still) {
        Object.assign(at, end, { x: middle.x + x, z: middle.z + z })
        return place()
      }
      const { long, path } = curve(from.far, far, Math.hypot(x - from.x, y - from.y, z - from.z))
      const lasts = ms ?? within((long / SPEED) * 1000, SHORTEST_MS, LONGEST_MS)
      let gone = 0
      flight = (dt) => {
        gone += dt * 1000
        const run = within(gone / lasts, 0, 1)
        const eased = run ** 3 * (run * (6 * run - 15) + 10)
        const { share, wide } = run < 1 ? path(eased * long) : { share: 1, wide: far }
        at.x = middle.x + from.x + (x - from.x) * share
        at.y = from.y + (y - from.y) * share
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
    /** One picture on. @param {number} dt seconds, by which all else moves too @returns {boolean} whether it still moves by itself */
    step(dt) {
      if (company) {
        const { to, at: was } = company
        at.x += to.x - was.x
        at.z += to.z - was.z
        company.at = { x: to.x, z: to.z }
      }
      if (flight && !flight(dt)) flight = undefined
      zoomed(dt)
      const goes = go(dt)
      place()
      return !!(flight || zoom || goes)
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
