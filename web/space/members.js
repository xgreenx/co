// Where each member is, from what it does: near its task's planet, on its way to another, or by the sun with no task.

/** @import { Act, Standing } from '../answers.js' */

/** @typedef {{ x: number, y: number, z: number }} Spot */
/**
 * @typedef {object} Flier
 * @property {string} name
 * @property {string | null} role
 * @property {'work' | 'wait' | 'rest' | 'way' | 'ask'} state way: it flies; ask: it speaks to somebody
 * @property {Spot} at
 * @property {Spot} to the way it looks, of any length
 */
/**
 * @typedef {object} Member
 * @property {Standing} now
 * @property {string | null} place the task it is at or flies to; null is the sun
 * @property {number} seat its angle round that place
 * @property {Spot} at
 * @property {Spot} to
 * @property {{ at: Spot, radius: number } | undefined} stood where its place was last, for one whose planet is gone
 * @property {string | undefined} visit the task an act sends it to, until it sets out
 * @property {{ from: Spot, since: number, takes: number } | undefined} flight
 * @property {{ whom: string | null, until: number } | undefined} speech whom: null for the owner
 * @property {number} until it stays where an act brought it, up to this second
 */

/** The longest a flight takes and the shortest, seconds, and how far it goes in one. */
const FLIGHT = { least: 1.6, most: 6, speed: 90 }
/** So many fly at once; the next one waits for a landing. */
const AT_ONCE = 6
/** An act older than this is over: nothing is played late. */
const LATE_MS = 30_000
const SPEECH = 4
const VISIT = 8
/** Seconds for one round about a planet. */
const ROUND = 40
/** The angle from one seat to the next: no two of them fall together. */
const SEAT = Math.PI * (3 - Math.sqrt(5))

/**
 * @param {(task: string | null) => { at: Spot, radius: number } | undefined} spot where a task's planet is now; the sun for null
 */
export function members(spot) {
  /** @type {Map<string, Member>} */
  const all = new Map()
  /** The acts of the last answer; none before the first. @type {Set<string> | undefined} */
  let known
  let clock = 0

  /** The task when it has a planet, else the sun. @param {string | null} task */
  const placed = (task) => (spot(task) ? task : null)

  /** Its place; where that was once its planet is gone. @param {Member} one */
  function home(one) {
    const here = spot(one.place)
    if (here) one.stood = { at: { x: here.at.x, y: here.at.y, z: here.at.z }, radius: here.radius }
    return here ?? one.stood
  }

  /** Where it hovers. @param {Member} one @returns {Spot} */
  function hover(one) {
    const { at, radius } = home(one) ?? { at: { x: 0, y: 0, z: 0 }, radius: 1 }
    const angle = one.seat * SEAT + (clock / ROUND) * 2 * Math.PI
    const far = radius * (1.7 + 0.12 * (one.seat % 4))
    return {
      x: at.x + Math.cos(angle) * far,
      y: at.y + radius * (0.25 + 0.2 * (one.seat % 3)),
      z: at.z + Math.sin(angle) * far,
    }
  }

  /** The first seat at `place` that nobody has. @param {string | null} place */
  function free(place) {
    const taken = new Set([...all.values()].filter((one) => one.place === place).map((one) => one.seat))
    let seat = 0
    while (taken.has(seat)) seat++
    return seat
  }

  /** @param {Member} one @param {string | null} place */
  function send(one, place) {
    if (one.place === place) return
    const seat = free(place)
    Object.assign(one, { place, seat, stood: undefined })
    const goal = hover(one)
    const far = Math.hypot(goal.x - one.at.x, goal.y - one.at.y, goal.z - one.at.z)
    one.flight = { from: one.at, since: clock, takes: Math.min(FLIGHT.most, Math.max(FLIGHT.least, far / FLIGHT.speed)) }
  }

  const flying = () => [...all.values()].filter((one) => one.flight).length

  return {
    /** How each stands now. Who is new is there at once. @param {Standing[]} standings */
    stand(standings) {
      const names = new Set(standings.map(({ name }) => name))
      for (const name of all.keys()) if (!names.has(name)) all.delete(name)
      for (const now of standings) {
        const one = all.get(now.name)
        if (one) {
          one.now = now
          continue
        }
        /** @type {Member} */
        const fresh = {
          now, place: placed(now.task), seat: free(placed(now.task)), at: { x: 0, y: 0, z: 0 }, to: { x: 1, y: 0, z: 0 },
          stood: undefined, visit: undefined, flight: undefined, speech: undefined, until: 0,
        }
        fresh.at = hover(fresh)
        all.set(now.name, fresh)
      }
    },

    /** Plays each act once and answers the new ones; those of the first answer have happened already. @param {Act[]} acts @param {number} now ms */
    play(acts, now) {
      const before = known
      known = new Set(acts.map(({ id }) => id))
      if (!before) return []
      const fresh = acts.filter((act) => !before.has(act.id) && now - Date.parse(act.at) <= LATE_MS)
      for (const act of fresh) {
        const one = act.act === 'fly' ? all.get(act.who) : act.act === 'say' ? all.get(act.from) : undefined
        if (!one) continue
        if (act.act === 'say') one.speech = { whom: act.to[0] ?? null, until: clock + SPEECH }
        if (act.act === 'fly') one.visit = act.task
      }
      return fresh
    },

    /** Sends each member to where it went in the past. @param {Act[]} acts */
    again(acts) {
      for (const act of acts) {
        const one = act.act === 'fly' && all.get(act.who)
        if (one) one.visit = act.task
      }
    },

    /** @param {number} dt seconds @param {boolean} [still] each is where it belongs at once @returns {Flier[]} */
    step(dt, still = false) {
      clock += dt
      for (const one of all.values()) {
        if (one.flight || (!still && flying() >= AT_ONCE)) continue
        if (one.visit && spot(one.visit)) {
          one.until = clock + FLIGHT.most + VISIT
          send(one, one.visit)
        } else if (clock >= one.until || !spot(one.place)) send(one, placed(one.now.task))
        one.visit = undefined
      }
      return [...all.values()].map((one) => {
        const { name, role, state } = one.now
        const goal = hover(one)
        const last = one.at
        const share = one.flight && !still ? (clock - one.flight.since) / one.flight.takes : 1
        if (one.flight && share < 1) {
          const { from } = one.flight
          const s = share * share * (3 - 2 * share)
          const far = Math.hypot(goal.x - from.x, goal.z - from.z)
          // It rises on the way, over the planets and the sun that lie between.
          const up = Math.sin(Math.PI * s) * far * 0.22
          one.at = { x: from.x + (goal.x - from.x) * s, y: from.y + (goal.y - from.y) * s + up, z: from.z + (goal.z - from.z) * s }
          one.to = turned(last, one.at, one.to)
          return { name, role, state: 'way', at: one.at, to: one.to }
        }
        one.flight = undefined
        one.at = goal
        if (one.speech && clock > one.speech.until) one.speech = undefined
        const whom = one.speech ? one.speech.whom : state === 'wait' ? one.now.to : undefined
        const other = whom === undefined ? undefined : whom === null ? spot(null)?.at : all.get(whom)?.at
        one.to = other ? turned(one.at, other, one.to) : turned(last, one.at, one.to)
        return { name, role, state: one.speech ? 'ask' : state, at: one.at, to: one.to }
      })
    },
  }
}

/** The way from `a` to `b`; the one before where they are the same place. @param {Spot} a @param {Spot} b @param {Spot} before */
function turned(a, b, before) {
  const way = { x: b.x - a.x, y: b.y - a.y, z: b.z - a.z }
  return Math.hypot(way.x, way.y, way.z) > 1e-6 ? way : before
}
