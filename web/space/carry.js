// A member in the hand: it follows the pointer, and over a task's planet it can be let go to work there.

import { called, el } from '../dom.js'
import { nameOf } from '../named.js'
import { Vector3 } from '../three/three.js'
import { MEMBER } from './look.js'

/** @import { Task } from '../answers.js' */
/** @import { crowd } from './crowd.js' */
/** @import { line, Point } from './line.js' */
/** @import { Hold, Planet } from './pull.js' */
/** @import { view } from './view.js' */

/** @typedef {(member: string, task: Task) => Promise<boolean>} Put whether its form could open */

/** How near the pointer takes a member, and how near it means a planet, px. */
const TAKES = { mouse: 14, touch: 24 }
const AIMS = 30
/** A finger hides what it holds, so that is drawn so many times larger. */
const SWELL = 1.6

/**
 * @param {HTMLElement} sky
 * @param {ReturnType<typeof view>} V
 * @param {ReturnType<typeof line>} words
 * @param {Pick<ReturnType<typeof crowd>, 'shown' | 'hold'>} crew
 * @param {() => Planet[]} planets
 * @param {Put} [put] without it nobody can be taken
 */
export function carry(sky, V, words, crew, planets, put) {
  const ring = el('span', 'space-aim')
  ring.hidden = true
  sky.append(ring)
  /** Where the mouse rests, with nothing in the hand. @type {Point | undefined} */
  let over
  const spot = new Vector3()

  /** @param {Point} q */
  function aimed({ x, y }) {
    const { left, top } = sky.getBoundingClientRect()
    const seen = planets().filter((one) => one.seen)
    const named = seen.find(({ title }) => {
      const box = title?.classList.contains('space-unseen') ? undefined : title?.getBoundingClientRect()
      return box && x + left >= box.left && x + left <= box.right && y + top >= box.top && y + top <= box.bottom
    })
    if (named) return named
    /** @type {Planet | undefined} */
    let best
    let least = 1
    for (const one of seen) {
      const away = Math.hypot(one.x - x, one.y - y) / Math.max(AIMS, one.px * 1.15)
      if (away >= least) continue
      best = one
      least = away
    }
    return best
  }

  /** @param {string} name @param {Task} task */
  const works = (name, task) => task.rows.some(({ owners }) => owners.includes(name))

  /** Says whom the pointer would take where it rests: members fly on, and the view turns. */
  function offer() {
    if (!over) return
    const name = under(over, false)
    sky.classList.toggle('space-take', !!name)
    if (name) words.name(nameOf(name), over)
    else words.hide()
  }

  /** The member under the pointer. @param {Point} q @param {boolean} touch */
  function under({ x, y }, touch) {
    if (!put) return undefined
    /** @type {string | undefined} */
    let best
    let least = 1
    for (const { name, at } of crew.shown()) {
      const seen = V.seen(at)
      if (seen.deep < V.eye.near) continue
      const away = Math.hypot(seen.x - x, seen.y - y) / Math.max(TAKES[touch ? 'touch' : 'mouse'], MEMBER * seen.unit)
      if (away >= least) continue
      best = name
      least = away
    }
    return best
  }

  return {
    under,
    offer,
    /** The mouse goes over the space with no button down. @param {Point} q */
    hover(q) {
      over = q
      offer()
    },
    /** The mouse left the space, or its button is down. */
    leave() {
      if (!over) return
      over = undefined
      sky.classList.remove('space-take')
      words.hide()
    },
    /** @param {string} name @param {boolean} touch @returns {Hold | undefined} */
    take(name, touch) {
      const one = crew.shown().find((one) => one.name === name)
      if (!one) return undefined
      const reach = spot.copy(one.at).distanceTo(V.eye.position)
      const who = nameOf(name)
      /** The planet under the hand, and the task he would be put on. @type {Planet | undefined} */
      let below
      /** @type {Planet | undefined} */
      let aim
      return {
        // A finger may rest before a planet and lift: until it pulls, it means none.
        move(q, pulled) {
          below = pulled ? aimed(q) : undefined
          aim = below && !works(name, below.task) ? below : undefined
          // Never behind the planet it is held over.
          const far = below ? Math.min(reach, below.seenAt.distanceTo(V.eye.position) - below.radius * 1.3) : reach
          V.aim(q.x, q.y).at(Math.max(far, V.eye.near * 2), spot)
          crew.hold(name, { x: spot.x, y: spot.y, z: spot.z }, touch ? SWELL : 1)
          words.say(!below ? `${who}: let go on a task` : aim ? `Put ${who} on ${called(aim.task)}` : `${who} is on ${called(below.task)} already`, q, touch)
          return true
        },
        hides: () => [below?.title],
        /** The ring goes round the planet, which goes on along its orbit. */
        frame() {
          ring.hidden = !aim
          if (!aim) return
          const wide = 2 * Math.max(AIMS, aim.px * 1.3)
          ring.style.width = ring.style.height = `${wide}px`
          ring.style.transform = `translate(${aim.x - wide / 2}px, ${aim.y - wide / 2}px)`
        },
        end() {
          ring.hidden = true
          crew.hold(name, undefined)
          const task = aim?.task
          return task && put && (() => put(name, task))
        },
        drop(thing) {
          if (below === thing) below = aim = undefined
          return false
        },
      }
    },
  }
}
