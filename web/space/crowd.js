// The members in the space, and the pods that fly when a request is merged: where each is comes from the answers, how it
// looks from the look.

import { acts, standings } from '../life.js'
import { Group, Vector3 } from '../three/three.js'
import { POD } from './look.js'
import { members } from './members.js'

/** @import { PerspectiveCamera } from 'three' */
/** @import { Act, Life, Parts } from '../answers.js' */
/** @import { Flock, Pods } from './look.js' */
/** @import { Spot } from './members.js' */

/** @typedef {{ at: Spot, radius: number }} Ball */

const ray = new Vector3()
const middle = new Vector3()

/**
 * @param {Flock} flock
 * @param {Pods} pods
 * @param {(task: string | null) => Ball | undefined} spot where a task's planet is now; the sun for null
 */
export function crowd(flock, pods, spot) {
  const all = members(spot)
  const object = new Group().add(flock.object, pods.object)
  /** The pods on their way, each round its task's planet. @type {{ task: string, since: number, seed: number }[]} */
  let flights = []
  let clock = 0
  /** @type {Parts} */
  let parts = {}
  /** @type {Life} */
  let life = {}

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
      const fliers = all.step(dt, still)
      const drawn = fliers.filter(({ at }) => !balls.some((ball) => hides(ball, at, eye.position)))
      const kinds = parts.look?.creatures ?? {}
      const reaches = flock.frame(drawn.map((one) => ({ ...one, kind: kinds[one.role ?? ''] })), eye, height, seconds)
      flights = still ? [] : flights.filter(({ task, since }) => seconds - since < pods.lasts && spot(task))
      const round = flights.flatMap(({ task, since, seed }) => {
        const planet = spot(task)
        return planet ? [{ at: planet.at, radius: planet.radius, since, seed }] : []
      })
      pods.frame(round, POD, height, seconds)
      const flies = flights.length > 0 || fliers.some(({ state }) => state === 'way')
      return { drawn: drawn.map(({ name, at }, i) => ({ name, at, reach: reaches[i] ?? 0 })), flies }
    },
    close() {
      flock.close()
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
