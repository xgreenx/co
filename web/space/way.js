// The way of a member: round its planet on a ring, and from one ring to another round the sun. It leaves a ring as it flew
// there and comes into the other the same way, at the ring's own pace, so nowhere is a bend sharp.

/** @typedef {{ x: number, y: number, z: number }} Spot */
/** @typedef {{ off: Spot, along: Spot }} Seat off: where it is from the middle; along: how it moves there, in a second */
/** @typedef {{ at: Spot, along: Spot }} End */

/** Seconds for one round about a planet; the same for all, so that no two at one planet meet. */
export const ROUND = 40
/** The angle from one seat to the next: no two of them fall together. */
const SEAT = Math.PI * (3 - Math.sqrt(5))
/** How wide a bend at the end of a flight is, and as a share of a short one. */
const BEND = { most: 260, share: 0.6 }
/** So many seconds it waits at most for its ring to lead the right way; and how much worse a second of waiting is. */
const WAITS = 20
const HURRY = 20
/** A flight may take so much longer, to come in the right way. */
const LONGER = [1, 1.15, 1.3, 1.5]
/** How high it rises over what lies between, as a share of the flight. */
const RISE = 0.09

/** @param {number} seat @param {number} seconds @param {number} wide the ring's radius @param {number} lean how much it rises, in its radius @returns {Seat} */
export function ring(seat, seconds, wide, lean) {
  const angle = seat * SEAT + (seconds / ROUND) * 2 * Math.PI
  const [c, s] = [Math.cos(angle) * wide, Math.sin(angle) * wide]
  const pace = (2 * Math.PI) / ROUND
  return { off: { x: c, y: s * lean, z: s }, along: { x: -s * pace, y: c * lean * pace, z: c * pace } }
}

/** From `a` to `b` with the slopes `da` and `db` at the ends. @param {number} a @param {number} b @param {number} da @param {number} db @param {number} k */
function bent(a, b, da, db, k) {
  const [q, c] = [k * k, k * k * k]
  return a * (2 * c - 3 * q + 1) + da * (c - 2 * q + k) + b * (3 * q - 2 * c) + db * (c - q)
}

/** From 0 to 1 without a jolt at either end. @param {number} k */
export const soft = (k) => k * k * k * (k * (k * 6 - 15) + 10)

/** The angle from `a` to `b` by the shorter way. @param {number} a @param {number} b */
const between = (a, b) => Math.atan2(Math.sin(b - a), Math.cos(b - a))

/** About how long the way is, round the sun. @param {Spot} a @param {Spot} b */
export function long(a, b) {
  const [near, far] = [Math.hypot(a.x, a.z), Math.hypot(b.x, b.z)]
  return Math.hypot((between(Math.atan2(a.z, a.x), Math.atan2(b.z, b.x)) * (near + far)) / 2, far - near)
}

/** The way it sets out from `a` for `b`, or comes in where `at` is `b`; of length 1. @param {Spot} a @param {Spot} b @param {Spot} at */
function heading(a, b, at) {
  const [near, far] = [Math.hypot(a.x, a.z), Math.hypot(b.x, b.z)]
  const round = between(Math.atan2(a.z, a.x), Math.atan2(b.z, b.x))
  const wide = Math.max(1, Math.hypot(at.x, at.z))
  const across = (round * (near + far)) / 2
  const [x, z] = [(-at.z * across + at.x * (far - near)) / wide, (at.x * across + at.z * (far - near)) / wide]
  const length = Math.max(1e-6, Math.hypot(x, z))
  return { x: x / length, y: 0, z: z / length }
}

/**
 * When to set out and how long to fly, so that both rings lead the way it goes: the seconds it waits, and those it takes.
 * @param {(seconds: number) => End} from the seat it leaves, so many seconds from now @param {(seconds: number) => End} to the one it comes to
 * @param {number} takes seconds of the flight at least
 */
export function aligned(from, to, takes) {
  /** @param {End} end @param {Spot} way */
  const along = ({ along }, way) => (along.x * way.x + along.z * way.z) / Math.max(1e-6, Math.hypot(along.x, along.z))
  let best = { waits: 0, takes, good: -Infinity }
  for (let waits = 0; waits <= WAITS; waits++)
    for (const longer of LONGER) {
      const [a, b] = [from(waits), to(waits + takes * longer)]
      const good = along(a, heading(a.at, b.at, a.at)) + along(b, heading(a.at, b.at, b.at)) - waits / HURRY
      if (good > best.good) best = { waits, takes: takes * longer, good }
    }
  return best
}

/**
 * Where it is on its flight.
 * @param {End} from @param {End} to
 * @param {number} turn how far it goes round the sun, in radians, as the picture before says; 0 at first for the shorter way
 * @param {number} takes seconds of the flight @param {number} share of its time, 0 to 1
 */
export function flown(from, to, turn, takes, share) {
  const { at: a, along: da } = from
  const { at: b, along: db } = to
  const [near, far] = [Math.max(1, Math.hypot(a.x, a.z)), Math.max(1, Math.hypot(b.x, b.z))]
  const start = Math.atan2(a.z, a.x)
  const goes = turn + between(turn, Math.atan2(b.z, b.x) - start)
  const length = Math.hypot((goes * (near + far)) / 2, far - near)
  /** The slopes along a ring at one end, and the pace there, which is the ring's own. @param {Spot} v @param {Spot} w @param {number} wide */
  const slope = (v, w, wide) => {
    const goes = Math.hypot(w.x, w.y, w.z) * takes
    const bend = Math.max(Math.min(BEND.most, length * BEND.share), goes, 1e-6)
    const pace = goes / bend
    const by = pace > 0 ? takes / pace : 0
    return [((v.x * w.z - v.z * w.x) / (wide * wide)) * by, ((v.x * w.x + v.z * w.z) / wide) * by, w.y * by, pace]
  }
  const [t0 = 0, r0 = 0, y0 = 0, p0 = 0] = slope(a, da, near)
  const [t1 = 0, r1 = 0, y1 = 0, p1 = 0] = slope(b, db, far)
  const k = bent(0, 1, p0, p1, share)
  const angle = start + bent(0, goes, t0, t1, k)
  const wide = bent(near, far, r0, r1, k)
  const y = bent(a.y, b.y, y0, y1, k) + RISE * length * Math.sin(Math.PI * k) ** 2
  return { at: { x: Math.cos(angle) * wide, y, z: Math.sin(angle) * wide }, turn: goes }
}
