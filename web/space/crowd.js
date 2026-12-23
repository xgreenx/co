// The members in the space: where each is comes from the answers, how each looks from the look.

import { acts, standings } from '../life.js'
import { Vector3 } from '../three/three.js'
import { members } from './members.js'

/** @import { PerspectiveCamera } from 'three' */
/** @import { Life, Parts } from '../answers.js' */
/** @import { Flock } from './look.js' */
/** @import { Spot } from './members.js' */

/** @typedef {{ at: Spot, radius: number }} Ball */

const ray = new Vector3()
const middle = new Vector3()

/**
 * @param {Flock} flock
 * @param {(task: string | null) => Ball | undefined} spot where a task's planet is now; the sun for null
 */
export function crowd(flock, spot) {
  const all = members(spot)
  /** @type {Parts} */
  let parts = {}
  /** @type {Life} */
  let life = {}

  function stand() {
    const { members: staff, tasks } = parts
    // Without the tasks nobody has a place yet, and all would start at the sun.
    all.stand(staff && tasks ? standings(staff, tasks, life.moves ?? { asks: [], messages: [], more: false }) : [])
  }

  return {
    object: flock.object,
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
      if (life.day && life.moves) all.play(acts(life.day.events, life.moves.messages), seen ? Date.now() : Infinity)
    },
    again: all.again,
    /**
     * Who is drawn, how far below its place each reaches, and whether one of them flies.
     * @param {number} dt seconds
     * @param {boolean} still each is where it belongs at once
     * @param {Ball[]} balls what may stand before a member
     * @param {PerspectiveCamera} eye
     * @param {number} height of the screen, px
     * @param {number} seconds
     */
    frame(dt, still, balls, eye, height, seconds) {
      const fliers = all.step(dt, still)
      const drawn = fliers.filter(({ at }) => !balls.some((ball) => hides(ball, at, eye.position)))
      const kinds = parts.look?.creatures ?? {}
      const reaches = flock.frame(drawn.map((one) => ({ ...one, kind: kinds[one.role ?? ''] })), eye, height, seconds)
      return { drawn: drawn.map(({ name, at }, i) => ({ name, at, reach: reaches[i] ?? 0 })), flies: fliers.some(({ state }) => state === 'way') }
    },
    close: flock.close,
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
