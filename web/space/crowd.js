// The members in the space, and the pods that fly when a request is merged: where each is comes from the answers, how it
// looks from the look.

import { acts, standings } from '../life.js'
import { SIGILS } from '../sigils.js'
import { Group, Vector3 } from '../three/three.js'
import { POD } from './look.js'
import { members } from './members.js'
import { trails } from './trails.js'

/** @import { PerspectiveCamera } from 'three' */
/** @import { Act, Life, Parts } from '../answers.js' */
/** @import { Flock, Pods } from './look.js' */
/** @import { Flier, Spot } from './members.js' */

/** @typedef {{ at: Spot, radius: number, planet?: { radius: number } }} Ball planet: how large it is as seen from home; who works on a
 *   star that has grown smaller than that is smaller too */

/** The radius of a ring: in the radii of what it goes round, and at least so many px for a planet far away. */
export const RING = { planet: 2.1, sun: 2.2, px: 32 }
/** The colour of a trail whose role has no emblem. */
const PLAIN = '#9fb3ad'

const ray = new Vector3()
const middle = new Vector3()

/**
 * @param {Flock} flock
 * @param {Pods} pods
 * @param {(task: string | null) => Ball | undefined} spot where a task's planet is now; the sun for null
 */
export function crowd(flock, pods, spot) {
  /** The px of a length of 1 at a distance of 1. */
  let zoom = 1
  const eyes = new Vector3()
  /** @param {string | null} place @param {Ball} ball */
  const far = (place, { at: { x, y, z }, radius }) =>
    place === null
      ? radius * RING.sun
      : Math.max(radius * RING.planet, (RING.px * eyes.distanceTo(middle.set(x, y, z))) / zoom)
  const all = members(spot, far)
  const lines = trails()
  const object = new Group().add(lines.object, flock.object, pods.object)
  /** The pods on their way, each round its task's planet. @type {{ task: string, since: number, seed: number }[]} */
  let flights = []
  let clock = 0
  /** Who is in the last picture. @type {Flier[]} */
  let shown = []
  /** @type {Parts} */
  let parts = {}
  /** @type {Life} */
  let life = {}

  /** @param {string | null} place */
  const share = (place) => {
    const ball = spot(place)
    return ball?.planet ? ball.radius / ball.planet.radius : 1
  }

  function stand() {
    const { members: staff, tasks } = parts
    // Without the tasks nobody has a place yet, and all would start at the sun.
    all.stand(staff && tasks ? standings(staff, tasks, life.moves ?? { asks: [], messages: [], more: false }) : [])
  }

  /** Sends a pod for each request that is merged. @param {Act[]} done */
  function launch(done) {
    for (const act of done)
      if (act.act === 'moon' && act.what === 'merged') flights.push({ task: act.task, since: clock, seed: Math.random() })
  }

  return {
    object,
    paint: flock.paint,
    shown: () => shown,
    hold: all.hold,
    /** @param {Parts} now */
    update(now) {
      parts = now
      stand()
    },
    /** @param {Life} now @param {boolean} seen whether what happened is played */
    live(now, seen) {
      life = now
      stand()
      if (!life.day || !life.moves) return
      launch(all.play(acts(life.day.events, life.moves.messages), seen ? Date.now() : Infinity))
    },
    /** Shows acts of the past once more. @param {Act[]} past */
    again(past) {
      all.again(past)
      launch(past)
    },
    /**
     * Who is drawn, how far below its place each reaches, and whether a member or a pod flies.
     * @param {number} dt seconds
     * @param {boolean} still each is where it belongs at once
     * @param {Ball[]} balls what may stand before a member
     * @param {PerspectiveCamera} eye
     * @param {number} height of the screen, px
     * @param {number} seconds
     */
    frame(dt, still, balls, eye, height, seconds) {
      clock = seconds
      zoom = (height / 2) * eye.projectionMatrix.elements[5]
      eyes.copy(eye.position)
      const fliers = all.step(dt, still)
      const drawn = fliers.filter(({ at }) => !balls.some((ball) => hides(ball, at, eye.position)))
      shown = drawn
      const kinds = parts.look?.creatures ?? {}
      const reaches = flock.frame(drawn.map((one) => ({ ...one, kind: kinds[one.role ?? ''], share: share(one.place) })), eye, height, seconds)
      const emblems = parts.look?.sigils ?? {}
      /** @param {{ role: string | null }} one */
      const sign = ({ role }) => (role !== null && Object.hasOwn(emblems, role) ? emblems[role] : undefined)
      /** @param {string | null} place */
      const about = (place) => {
        const ball = spot(place)
        return ball && { at: ball.at, far: far(place, ball) }
      }
      // Who rests lays none, so each trail tells of work.
      lines.frame((still ? [] : fliers).map((one) => ({ ...one, rests: one.state === 'rest', colour: SIGILS[sign(one) ?? '']?.colour ?? PLAIN })), about, eye, height, seconds)
      flights = still ? [] : flights.filter(({ task, since }) => seconds - since < pods.lasts && spot(task))
      const round = flights.flatMap(({ task, since, seed }) => {
        const planet = spot(task)
        return planet ? [{ at: planet.at, radius: planet.radius, since, seed }] : []
      })
      pods.frame(round, POD, height, seconds)
      const flies = flights.length > 0 || fliers.some(({ state }) => state === 'way')
      return { drawn: drawn.map((one, i) => ({ name: one.name, at: one.at, reach: reaches[i] ?? 0, sign: sign(one), place: one.place, close: one.close, rests: one.state === 'rest' || (one.state === 'wait' && !one.close) })), flies }
    },
    close() {
      flock.close()
      lines.close()
      pods.close()
    },
  }
}

/** Whether a ball stands between the eye and a spot. @param {Ball} ball @param {Spot} at @param {Vector3} eye */
export function hides({ at: { x, y, z }, radius }, at, eye) {
  ray.set(at.x, at.y, at.z).sub(eye)
  const far = ray.length()
  ray.divideScalar(far)
  middle.set(x, y, z).sub(eye)
  const along = middle.dot(ray)
  return along > 0 && along < far && middle.lengthSq() - along * along < radius * radius
}
