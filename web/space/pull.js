// What the hand takes and lets go somewhere else: a member onto a task, a planet onto another orbit.

/** @import { Task } from '../answers.js' */
/** @import { carry } from './carry.js' */
/** @import { Thing } from './hands.js' */
/** @import { line, Point } from './line.js' */
/** @import { shift } from './shift.js' */

/** @typedef {Thing & { task: Task, mark: HTMLElement }} Planet */
/**
 * @typedef {object} Hold something in the hand
 * @property {Planet} [planet] the planet that is held
 * @property {(q: Point, pulled: boolean) => boolean} move whether it comes along; pulled: false while a finger only rests
 * @property {() => (HTMLElement | undefined)[]} hides the words that go while it is held
 * @property {() => void} [frame] draws what it would go to
 * @property {() => (() => Promise<boolean>) | undefined} end it goes back; what letting it go here does, which tells whether its form could open
 * @property {(thing: Thing) => boolean} drop a planet is gone; whether this goes with it
 */
/** @typedef {(touch: boolean) => Hold | undefined} Take */

/** Members circle the planets: a finger so near a planet's middle, in its radii and px, means the planet. */
const MIDDLE = 0.5
const NEAR = 6

/**
 * @param {ReturnType<typeof line>} words
 * @param {ReturnType<typeof carry>} members
 * @param {ReturnType<typeof shift>} planets
 */
export function pull(words, members, planets) {
  /** @type {{ hold: Hold, q: Point, touch: boolean } | undefined} */
  let held

  return {
    /** What a press there would take. @param {Point} q @param {Thing | null} thing @param {boolean} finger @returns {Take | undefined} */
    finds(q, thing, finger) {
      const planet = planets.find(thing)
      const middle = finger && planet && Math.hypot(planet.x - q.x, planet.y - q.y) < planet.px * MIDDLE + NEAR
      const name = middle ? undefined : members.under(q, finger)
      if (name) return (touch) => members.take(name, touch)
      return planet && ((touch) => planets.take(planet, q, touch))
    },
    /** @param {Take} take @param {Point} q @param {boolean} touch @returns {Planet | undefined} the planet it took */
    take(take, q, touch) {
      members.leave()
      const hold = take(touch)
      held = hold && { hold, q, touch }
      return hold?.planet
    },
    /** Whether something comes along. @param {Point} q @param {boolean} pulled */
    move(q, pulled) {
      if (!held) return false
      held.q = q
      return held.hold.move(q, pulled)
    },
    /** @param {boolean} [lets] over a goal it goes there; else nothing is sent */
    async end(lets = false) {
      if (!held) return
      const { hold, q, touch } = held
      held = undefined
      words.hide()
      words.cover()
      const send = hold.end()
      if (lets && send && !(await send())) words.tell('The form did not load. Load the page again', q, touch)
    },
    frame() {
      members.offer()
      held?.hold.frame?.()
      if (held) words.cover(held.hold.hides())
    },
    busy: () => !!held,
    /** @param {Thing} thing */
    drop(thing) {
      if (held?.hold.drop(thing)) void this.end()
    },
    /** The member there. */
    under: members.under,
    hover: members.hover,
    leave: members.leave,
  }
}
