// Where each member is, from what it does: round its task's planet while it works, on its way as its task changes, or by the
// sun at rest.

import { aligned, flown, long, ring, soft } from './way.js'

/** @import { Act, Standing } from '../answers.js' */
/** @import { Seat } from './way.js' */

/** @typedef {{ x: number, y: number, z: number }} Spot */
/**
 * @typedef {object} Flier
 * @property {string} name
 * @property {string | null} role
 * @property {'work' | 'wait' | 'rest' | 'way' | 'ask'} state way: it flies; ask: it speaks to somebody
 * @property {Spot} at
 * @property {Spot} to the way it looks, of any length
 * @property {string | null} place the task it is at, or the nearer one of the two it flies between; null is the sun
 * @property {number} close how far it has come towards the sun with a question for the owner, 0 to 1
 * @property {number} held how far it belongs to that place, 0 to 1: one on its ring moves on with the planet
 * @property {number} [swell] how many times its size it is drawn
 */
/**
 * @typedef {object} Member
 * @property {Standing} now
 * @property {string | null} place the task it is at or flies to; null is the sun
 * @property {number} seat its angle round that place
 * @property {Spot} at
 * @property {Spot} to
 * @property {{ at: Spot, radius: number } | undefined} stood where its place was last, for one whose planet is gone
 * @property {string | undefined} visit the task a playback sends it to, until it sets out
 * @property {{ place: string | null, stood: { at: Spot, radius: number } | undefined, seat: number, close: number, since: number, takes: number, turn: number } | undefined} flight
 *   place, stood, seat, close: those it leaves; since: when it sets out, which may be a little later
 * @property {{ at: Spot, swell: number } | undefined} hand where a hand holds it, and how many times its size it is there
 * @property {{ from: Spot, since: number } | undefined} back it was let go there and flies home
 * @property {{ whom: string | null, until: number } | undefined} speech whom: null for the owner
 * @property {number} close how far it has come towards the sun with a question for the owner, 0 to 1
 * @property {number} worked the second it was last seen at work
 * @property {number} until it stays where a playback brought it, up to this second
 */

/** The longest a flight takes and the shortest, seconds, and how far it goes in one. */
const FLIGHT = { least: 5, most: 12, speed: 110 }
/** So many fly at once; the next one waits for a landing. */
const AT_ONCE = 6
/** An act older than this is over: nothing is played late. */
const LATE_MS = 30_000
const SPEECH = 4
const VISIT = 8
/** The seconds in which one that was let go is back where it belongs. */
const BACK = 1.4
/** So long it stays at a task it no longer works on, so that a short rest sends nobody off. */
const LINGERS = 120
/** How far the rings round a place lean, each place its own way, so that those of two near ones meet nowhere. @param {string | null} place */
const leans = (place) => 0.16 + 0.24 * Math.sin([...(place ?? '')].reduce((sum, letter) => sum * 31 + letter.charCodeAt(0), 0) % 997)

/** How much wider each of a planet's three rings is than the one before, in the radius of the first. */
const WIDER = 0.14
/** Who asks the owner something comes so much closer to the sun, over so many seconds. */
const CLOSER = 0.3
const COMES = 3
/** How far from a body its first ring is, in its radii; the sun's is `null`. @param {string | null} place @param {{ radius: number }} body */
const usual = (place, { radius }) => radius * (place === null ? 2.2 : 2.1)

/**
 * @param {(task: string | null) => { at: Spot, radius: number } | undefined} spot where a task's planet is now; the sun for null
 * @param {(place: string | null, body: { at: Spot, radius: number }) => number} [far] the radius of the ring round it
 */
export function members(spot, far = usual) {
  /** @type {Map<string, Member>} */
  const all = new Map()
  /** The acts of the last answer; none before the first. @type {Set<string> | undefined} */
  let known
  let clock = 0

  /** The task when it has a planet, else the sun. @param {string | null} task */
  const placed = (task) => (spot(task) ? task : null)

  /** Where it belongs: at its task while it works and a little longer, else by the sun. @param {Member} one */
  function goal(one) {
    if (one.now.state === 'work') return placed(one.now.task)
    return clock - one.worked < LINGERS && spot(one.place) ? one.place : null
  }

  /** Whether it asks the owner something. @param {Member} one */
  const asksOwner = ({ now, speech }) => (now.state === 'wait' && now.to === null) || (!!speech && speech.whom === null)

  /** Its place; where that was once its planet is gone. @param {Member} one */
  function home(one) {
    const here = spot(one.place)
    if (here) one.stood = { at: { x: here.at.x, y: here.at.y, z: here.at.z }, radius: here.radius }
    return here ?? one.stood
  }

  /**
   * A seat on a ring round a body, at a second. All at rest share the sun's one ring.
   * @param {string | null} place @param {{ at: Spot, radius: number }} body @param {number} seat @param {number} seconds
   * @param {number} [close] how far it has come towards the sun with a question, 0 to 1
   */
  function on(place, body, seat, seconds, close = 0) {
    const wide = far(place, body) * (place === null ? 1 - CLOSER * soft(close) : 1 + WIDER * (seat % 3))
    const { off, along } = ring(seat, seconds, wide, leans(place))
    return { at: { x: body.at.x + off.x, y: body.at.y + off.y, z: body.at.z + off.z }, along }
  }
  const NOWHERE = { at: { x: 0, y: 0, z: 0 }, radius: 1 }

  /** Where it flies round its place. @param {Member} one @param {number} [seconds] */
  const hover = (one, seconds = clock) => on(one.place, home(one) ?? NOWHERE, one.seat, seconds, one.close)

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
    home(one)
    const { place: left, stood, seat, close } = one
    Object.assign(one, { place, seat: free(place), stood: undefined, close: 0 })
    const body = home(one) ?? NOWHERE
    const start = stood ?? NOWHERE
    const takes = Math.min(FLIGHT.most, Math.max(FLIGHT.least, long(start.at, body.at) / FLIGHT.speed))
    const moment = aligned(
      (seconds) => on(left, start, seat, clock + seconds, close),
      (seconds) => on(place, body, one.seat, clock + seconds),
      takes,
    )
    one.flight = { place: left, stood, seat, close, since: clock + moment.waits, takes: moment.takes, turn: 0 }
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
        const place = now.state === 'work' ? placed(now.task) : null
        /** @type {Member} */
        const fresh = {
          now, place, seat: free(place), at: { x: 0, y: 0, z: 0 }, to: { x: 1, y: 0, z: 0 },
          stood: undefined, visit: undefined, flight: undefined, hand: undefined, back: undefined, speech: undefined, until: 0, worked: clock, close: 0,
        }
        fresh.at = hover(fresh).at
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
        const one = act.act === 'say' && all.get(act.from)
        if (one) one.speech = { whom: act.to[0] ?? null, until: clock + SPEECH }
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

    /** A hand holds it there, or lets it go. @param {string} name @param {Spot | undefined} at @param {number} [swell] */
    hold(name, at, swell = 1) {
      const one = all.get(name)
      if (!one) return
      if (at) Object.assign(one, { hand: { at, swell }, back: undefined, flight: undefined })
      else if (one.hand) Object.assign(one, { hand: undefined, back: { from: one.hand.at, since: clock } })
    },

    /** @param {number} dt seconds @param {boolean} [still] each is where it belongs at once @returns {Flier[]} */
    step(dt, still = false) {
      clock += dt
      for (const one of all.values()) {
        if (one.now.state === 'work') one.worked = clock
        if (one.flight || one.hand || one.back || (!still && flying() >= AT_ONCE)) continue
        if (one.visit && spot(one.visit)) {
          one.until = clock + FLIGHT.most + VISIT
          send(one, one.visit)
        } else if (clock >= one.until || !spot(one.place)) send(one, goal(one))
        one.visit = undefined
      }
      return [...all.values()].map((one) => {
        const { name, role, state } = one.now
        const last = one.at
        const { flight, hand, back } = one
        if (hand) {
          const { at, swell } = hand
          Object.assign(one, { at, to: turned(last, at, one.to) })
          return { name, role, state: 'way', at, to: one.to, place: one.place, close: 0, held: 0, swell }
        }
        const home = back && !still ? (clock - back.since) / BACK : 1
        if (back && home < 1) {
          const at = between(back.from, hover(one).at, soft(home))
          Object.assign(one, { at, to: turned(last, at, one.to) })
          return { name, role, state: 'way', at, to: one.to, place: one.place, close: 0, held: 0 }
        }
        one.back = undefined
        const share = flight && !still ? (clock - flight.since) / flight.takes : 1
        if (flight && share < 1) {
          const left = spot(flight.place)
          if (left) flight.stood = { at: { ...left.at }, radius: left.radius }
          const from = on(flight.place, flight.stood ?? NOWHERE, flight.seat, Math.min(clock, flight.since), flight.close)
          if (share <= 0) {
            Object.assign(one, { at: from.at, to: from.along })
            return { name, role, state, at: one.at, to: one.to, place: flight.place, close: flight.close, held: 1 }
          }
          const { at, turn } = flown(from, hover(one, flight.since + flight.takes), flight.turn, flight.takes, share)
          Object.assign(one, { at, to: turned(last, at, one.to) })
          flight.turn = turn
          const held = 1 - soft(Math.min(1, share * 4, (1 - share) * 4))
          return { name, role, state: 'way', at, to: one.to, place: share < 0.5 ? flight.place : one.place, close: 0, held }
        }
        const asks = asksOwner(one)
        one.close = still ? Number(asks) : Math.min(1, Math.max(0, one.close + (asks ? dt : -dt) / COMES))
        const { at: here, along } = hover(one)
        one.flight = undefined
        one.at = here
        if (one.speech && clock > one.speech.until) one.speech = undefined
        const whom = one.speech ? one.speech.whom : state === 'wait' ? one.now.to : undefined
        const other = whom === undefined ? undefined : whom === null ? spot(null)?.at : all.get(whom)?.at
        one.to = other ? turned(one.at, other, one.to) : along
        return { name, role, state: one.speech ? 'ask' : state, at: one.at, to: one.to, place: one.place, close: one.close, held: 1 }
      })
    },
  }
}

/** @param {Spot} a @param {Spot} b @param {number} share */
const between = (a, b, share) => ({ x: a.x + (b.x - a.x) * share, y: a.y + (b.y - a.y) * share, z: a.z + (b.z - a.z) * share })

/** The way from `a` to `b`; the one before where they are the same place. @param {Spot} a @param {Spot} b @param {Spot} before */
function turned(a, b, before) {
  const way = { x: b.x - a.x, y: b.y - a.y, z: b.z - a.z }
  return Math.hypot(way.x, way.y, way.z) > 1e-6 ? way : before
}
