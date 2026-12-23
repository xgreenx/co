// How a planet answers the hand: it leans toward the pointer, swirls under a stroke, stretches when it is pulled, and
// settles like something heavy in water.

import { Quaternion, Vector3 } from '../three/three.js'
import { within } from '../map/camera.js'

/**
 * @typedef {object} Touch what a planet moves by
 * @property {number} time seconds; it only grows, and slower while nobody is on the task
 * @property {Quaternion} turn how far the inside has turned
 * @property {Vector3} lean toward the pointer, up to 1 long
 * @property {Vector3} pull against the drag, up to 1 long; it swings back past zero
 * @property {number} stir 0 to 1: how much he has just stirred it
 */

const STEP = 1 / 120
/** A turn a minute, round an axis of its own. */
const OWN = 0.105
const AXIS = new Vector3(0.18, 0.96, 0.2).normalize()
const ASLEEP = 0.3
/** Springs, stiffness and damping: close in the hand, soft on the way home. */
const HAND = /** @type {const} */ ([95, 17])
const HOME = /** @type {const} */ ([13, 4.9])
const LEAN = /** @type {const} */ ([16, 6.4])
const PULL = /** @type {const} */ ([52, 6.2])
const FASTEST = 5

/** @param {{ radius: number, seed: number }} of */
export function touch({ radius, seed }) {
  /** @type {Touch} */
  const state = {
    time: seed * 37,
    turn: new Quaternion().setFromAxisAngle(AXIS, seed * 1.7),
    lean: new Vector3(),
    pull: new Vector3(),
    stir: 0,
  }
  /** How far it is from its place. */
  const at = new Vector3()
  const speed = { at: new Vector3(), lean: new Vector3(), pull: new Vector3() }
  const whirl = new Vector3()
  const hand = new Vector3()
  const pointer = new Vector3()
  const none = new Vector3()
  const a = new Vector3()
  const turned = new Quaternion()
  let held = false
  let pace = 1
  let left = 0

  /**
   * @param {Vector3} what
   * @param {Vector3} how its speed
   * @param {Vector3} goal
   * @param {readonly [number, number]} spring
   */
  function spring(what, how, goal, [stiff, damp]) {
    a.copy(goal).sub(what).multiplyScalar(stiff).addScaledVector(how, -damp)
    how.addScaledVector(a, STEP)
    what.addScaledVector(how, STEP)
  }

  return {
    state,
    at,
    /** The hand holds it, this far from its place. @param {Vector3} from */
    hold(from) {
      held = true
      hand.copy(from)
    },
    free() {
      held = false
    },
    /** Where the pointer is, seen from its middle; none when it is far. @param {Vector3 | null} from */
    near(from) {
      if (!from) return pointer.set(0, 0, 0)
      const away = from.length() / radius
      return pointer.copy(from).setLength(within(away * 1.6, 0, 1) * within((3.4 - away) / 2.2, 0, 1))
    },
    /** The pointer went over it. @param {Vector3} by @param {Vector3} toViewer 1 long */
    stroke(by, toViewer) {
      whirl.add(a.copy(toViewer).cross(by).multiplyScalar(1.5 / radius)).clampLength(0, FASTEST)
      state.stir = Math.min(1, state.stir + (by.length() / radius) * 0.45)
    },
    /** @param {number} dt seconds @param {boolean} awake whether somebody is on the task */
    step(dt, awake) {
      for (left = Math.min(left + dt, 0.1); left >= STEP; left -= STEP) {
        spring(at, speed.at, held ? hand : none, held ? HAND : HOME)
        spring(state.pull, speed.pull, turnedBy.copy(speed.at).multiplyScalar(1 / (radius * 5)).clampLength(0, 1), PULL)
        spring(state.lean, speed.lean, held ? none : pointer, LEAN)
        state.stir = Math.max(state.stir, Math.min(1, state.pull.length() * 0.8)) * Math.exp(-STEP / 1.1)
        whirl.multiplyScalar(Math.exp(-STEP / 1.5))
        pace += ((awake ? 1 : ASLEEP) - pace) * STEP * 1.5
        state.time += STEP * pace
        a.copy(whirl).addScaledVector(AXIS, OWN * pace)
        const angle = a.length()
        if (angle) state.turn.premultiply(turned.setFromAxisAngle(a.divideScalar(angle), angle * STEP)).normalize()
      }
    },
    /** Whether the hand still moves it, so that pictures should follow each other closely. */
    lively: () =>
      held ||
      at.length() > radius * 0.004 ||
      speed.at.length() > radius * 0.01 ||
      speed.pull.length() > 0.02 ||
      speed.lean.length() > 0.02 ||
      state.stir > 0.04,
  }
}

const turnedBy = new Vector3()
