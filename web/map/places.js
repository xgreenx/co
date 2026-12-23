// Where each planet stands: on the orbit of its priority, in a direction that it keeps.

/** @import { Orbit } from '../answers.js' */

/**
 * @typedef {{ id: string, orbit: Orbit | null, radius: number, room: number }} Body room: what stays free round it
 * @typedef {{ x: number, y: number, radius: number, room: number, angle: number, orbit: Orbit | null }} Place
 * @typedef {{ at: Map<string, Place>, rings: Map<Orbit | null, number>, wide: number }} Places
 *   rings: how far each orbit is from the sun, up and down; sideways it is `wide` times that
 */

export const SUN = 150

/** The orbits from the sun outwards, each with its least distance from the one before; the last is for the unplaced. */
const DISTANCES = /** @type {const} */ ([
  ['now', 360],
  ['next', 312],
  ['later', 274],
  [null, 170],
])
const TURN = Math.PI / 90
const FARTHER = 20

/**
 * @param {number} angle
 * @param {number} distance
 * @param {number} wide
 */
export const point = (angle, distance, wide) => ({
  x: Math.round(Math.cos(angle) * distance * wide),
  y: Math.round(Math.sin(angle) * distance),
})

/**
 * The same input gives the same places. A body that stays on its orbit keeps its direction, and one that comes to an
 * orbit takes the free spot nearest to its own.
 * @param {Body[]} bodies
 * @param {number} wide
 * @param {Places} [before]
 * @returns {Places}
 */
export function places(bodies, wide, before) {
  /** @type {Places} */
  const made = { at: new Map(), rings: new Map(), wide }
  let last = 0
  DISTANCES.forEach(([orbit, distance], turn) => {
    const mine = bodies.filter((body) => body.orbit === orbit).sort((a, b) => (a.id < b.id ? -1 : 1))
    const even = spreadEvenly(mine, turn * 2.4)
    /** @param {Body} body */
    const rank = ({ id }) => {
      const was = before?.at.get(id)
      return was ? (was.orbit === orbit ? 0 : 1) : 2
    }
    const wishes = mine
      .map((body) => ({ body, angle: before?.at.get(body.id)?.angle ?? even.get(body.id) ?? 0, rank: rank(body) }))
      .sort((a, b) => a.rank - b.rank)

    const unchanged =
      before?.wide === wide &&
      wishes.every((wish) => wish.rank === 0) &&
      [...before.at.values()].filter((place) => place.orbit === orbit).length === mine.length
    let ring = Math.max(last + distance, unchanged ? (before.rings.get(orbit) ?? 0) : 0)
    let set = lay(wishes, ring, made)
    while (!set) {
      ring += FARTHER
      set = lay(wishes, ring, made)
    }
    for (const [id, place] of set) made.at.set(id, place)
    made.rings.set(orbit, ring)
    last = ring
  })
  return made
}

/**
 * A direction for each, the large ones with more of the ring.
 * @param {Body[]} bodies
 * @param {number} from
 * @returns {Map<string, number>}
 */
function spreadEvenly(bodies, from) {
  const all = bodies.reduce((sum, { radius, room }) => sum + radius + room, 0)
  const angles = new Map()
  let run = 0
  for (const { id, radius, room } of bodies) {
    angles.set(id, ((run + (radius + room) / 2) / all) * 2 * Math.PI + from)
    run += radius + room
  }
  return angles
}

/**
 * All of them on one ring, or none when it is too full.
 * @param {{ body: Body, angle: number }[]} wishes
 * @param {number} ring
 * @param {Places} inner
 */
function lay(wishes, ring, { at, wide }) {
  /** @type {Map<string, Place>} */
  const set = new Map()
  for (const { body, angle } of wishes) {
    const place = spot(body, angle, ring, wide, [...at.values(), ...set.values()])
    if (!place) return undefined
    set.set(body.id, place)
  }
  return set
}

/**
 * The free spot on the ring that is nearest to the direction asked for.
 * @param {Body} body
 * @param {number} angle
 * @param {number} ring
 * @param {number} wide
 * @param {Place[]} taken
 * @returns {Place | undefined}
 */
function spot({ orbit, radius, room }, angle, ring, wide, taken) {
  for (let step = 0; step <= Math.PI / TURN; step++) {
    for (const turned of step ? [angle + step * TURN, angle - step * TURN] : [angle]) {
      const { x, y } = point(turned, ring, wide)
      const free = taken.every(
        (other) => Math.hypot(x - other.x, y - other.y) >= radius + room + other.radius + other.room,
      )
      if (free) return { x, y, radius, room, angle: turned, orbit }
    }
  }
  return undefined
}
