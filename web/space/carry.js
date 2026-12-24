// A member in the hand: it follows the pointer, and over a task's planet it can be let go to work there.

import { called, el } from '../dom.js'
import { nameOf } from '../named.js'
import { Vector3 } from '../three/three.js'
import { MEMBER } from './look.js'

/** @import { Task } from '../answers.js' */
/** @import { crowd } from './crowd.js' */
/** @import { Thing } from './hands.js' */
/** @import { view } from './view.js' */

/** @typedef {Thing & { task: Task }} Aim */
/** @typedef {(member: string, task: Task) => Promise<boolean>} Put whether its form could open */

/** How near the pointer takes a member, and how near it means a planet, px. */
const TAKES = { mouse: 14, touch: 24 }
const AIMS = 30
/** The words stand so far over the pointer, clear of a finger, px. */
const OVER = { mouse: 26, touch: 64 }
const TOLD_MS = 4000
/** A finger hides what it holds, so that is drawn so many times larger. */
const SWELL = 1.6

/**
 * @param {HTMLElement} sky
 * @param {ReturnType<typeof view>} V
 * @param {ReturnType<typeof crowd>} crew
 * @param {() => Aim[]} planets
 * @param {Put} [put] without it nobody can be taken
 */
export function carry(sky, V, crew, planets, put) {
  const words = el('span', 'space-carry')
  words.ariaLive = 'polite'
  const ring = el('span', 'space-aim')
  words.hidden = ring.hidden = true
  sky.append(ring, words)
  /** @type {{ name: string, far: number, touch: boolean, aim: Aim | undefined } | undefined} */
  let held
  let telling = 0
  /** The title of the planet under the hand. @type {HTMLElement | undefined} */
  let below
  /** Where the mouse rests, with nothing in the hand. @type {{ x: number, y: number } | undefined} */
  let over
  /** @type {HTMLElement[]} */
  let covered = []
  const spot = new Vector3()

  /** @param {{ x: number, y: number }} q */
  function aimed({ x, y }) {
    const { left, top } = sky.getBoundingClientRect()
    const seen = planets().filter((one) => one.seen)
    const named = seen.find(({ title }) => {
      const box = title?.classList.contains('space-unseen') ? undefined : title?.getBoundingClientRect()
      return box && x + left >= box.left && x + left <= box.right && y + top >= box.top && y + top <= box.bottom
    })
    if (named) return named
    /** @type {Aim | undefined} */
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

  /** The words that the line lies on give way to it, and those of the planet under the hand. */
  function cover() {
    const line = words.getBoundingClientRect()
    /** @param {HTMLElement} title */
    const lies = (title) => {
      const box = title.getBoundingClientRect()
      return box.left < line.right && box.right > line.left && box.top < line.bottom && box.bottom > line.top
    }
    const now = held ? planets().flatMap(({ title }) => (title && (title === below || lies(title)) ? [title] : [])) : []
    for (const title of covered) if (!now.includes(title)) title.classList.remove('space-covered')
    for (const title of now) title.classList.add('space-covered')
    covered = now
  }

  /** @param {string} text @param {{ x: number, y: number }} q @param {boolean} touch */
  function say(text, { x, y }, touch) {
    clearTimeout(telling)
    telling = 0
    // Set only when it changes: a reader says it anew each time.
    if (words.textContent !== text) words.textContent = text
    words.hidden = false
    const half = words.offsetWidth / 2 + 8
    const at = Math.min(Math.max(x, half), Math.max(V.size.w - half, half))
    words.style.transform = `translate(${at}px, ${Math.max(y - OVER[touch ? 'touch' : 'mouse'], 24)}px) translate(-50%, -50%)`
  }

  /** Says whom the pointer would take where it rests: members fly on, and the view turns. */
  function offer() {
    const name = over && under(over, false)
    sky.classList.toggle('space-take', !!name)
    if (telling) return
    if (over && name) say(nameOf(name), over, false)
    else words.hidden = true
  }

  /** The member under the pointer. @param {{ x: number, y: number }} q @param {boolean} touch */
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

  /** The mouse left the space, or its button is down. */
  function leave() {
    if (!over) return
    over = undefined
    offer()
  }

  return {
    under,
    /** The mouse goes over the space with no button down. @param {{ x: number, y: number }} q */
    hover(q) {
      over = q
      offer()
    },
    leave,
    /** @param {string} name @param {boolean} touch */
    take(name, touch) {
      const one = crew.shown().find((one) => one.name === name)
      if (!one) return
      leave()
      held = { name, far: spot.copy(one.at).distanceTo(V.eye.position), touch, aim: undefined }
    },
    /** @param {{ x: number, y: number }} q @param {boolean} pulled not yet, and it means no planet: a finger may rest before one and lift */
    move(q, pulled) {
      if (!held) return
      const { name, touch } = held
      const aim = pulled ? aimed(q) : undefined
      held.aim = aim && !works(name, aim.task) ? aim : undefined
      // Never behind the planet it is held over.
      const far = aim ? Math.min(held.far, aim.seenAt.distanceTo(V.eye.position) - aim.radius * 1.3) : held.far
      V.aim(q.x, q.y).at(Math.max(far, V.eye.near * 2), spot)
      crew.hold(name, { x: spot.x, y: spot.y, z: spot.z }, touch ? SWELL : 1)
      below = aim?.title
      const who = nameOf(name)
      say(!aim ? `${who}: let go on a task` : held.aim ? `Put ${who} on ${called(aim.task)}` : `${who} is on ${called(aim.task)} already`, q, touch)
    },
    /** Draws the ring round the planet it is held over, which goes on along its orbit. */
    frame() {
      if (over) offer()
      if (held || covered.length) cover()
      const aim = held?.aim
      ring.hidden = !aim
      if (!aim) return
      const wide = 2 * Math.max(AIMS, aim.px * 1.3)
      ring.style.width = ring.style.height = `${wide}px`
      ring.style.transform = `translate(${aim.x - wide / 2}px, ${aim.y - wide / 2}px)`
    },
    /** It flies back to where it belongs; let go over a task it is put on it. @param {boolean} lets */
    async end(lets) {
      if (!held) return
      const { name, aim, touch } = held
      held = undefined
      words.hidden = true
      cover()
      crew.hold(name, undefined)
      if (!lets || !aim || !put) return
      const { x, y, task } = aim
      if (await put(name, task)) return
      say('The form did not load. Load the page again', { x, y }, touch)
      telling = window.setTimeout(() => {
        telling = 0
        words.hidden = true
      }, TOLD_MS)
    },
    busy: () => !!held,
    /** @param {Thing} thing */
    drop(thing) {
      if (held?.aim === thing) held.aim = undefined
    },
    close: () => clearTimeout(telling),
  }
}
