// What the pointer, the fingers, the wheel and the keyboard do: the space is flown through, and a planet that is close is
// stroked and pulled.

import { Plane, Vector3 } from '../three/three.js'
import { within } from '../map/camera.js'

/** @import { Spot, view } from './view.js' */
/** @import { touch } from './touch.js' */
/** @import { carry } from './carry.js' */
/** @import { shift } from './shift.js' */
/**
 * @typedef {object} Thing the sun or a planet
 * @property {Vector3} at its place, without what the hand does to it
 * @property {Vector3} seenAt where it is drawn
 * @property {number} radius
 * @property {number} reach how many radii it takes up with what circles it
 * @property {number} px its radius on the screen
 * @property {number} x
 * @property {number} y
 * @property {boolean} seen
 * @property {ReturnType<typeof touch>} [touch]
 * @property {HTMLElement} [title] its words, which mean it too
 *
 * @typedef {object} Does
 * @property {() => Thing[]} things
 * @property {(thing: Thing) => void} press
 * @property {(thing: Thing) => void} fly
 * @property {(spot: Spot) => void} toward a flight to an empty place
 * @property {() => void} home
 * @property {() => void} back one step out
 * @property {() => void} moved something has to be drawn
 * @property {ReturnType<typeof carry>} carry takes a member in the hand
 * @property {ReturnType<typeof shift>} shift takes a planet along
 */

const PRESS = 6
/** From this radius on the screen a planet is large enough for the hand. */
const LARGE = 14
const FINGER = 20
/** A finger that rests this long on a member takes it; one that moves sooner turns the view. */
const TAKE_RESTS_MS = 200
const NEAR_WHEEL = 60
/** A wheel that rests this long, or a pointer that goes this far, px, aims anew. */
const WHEEL_RESTS_MS = 500
const AIM_MOVES = 8
const LARGER = 1.5
const LINE = 30
const WHEEL = 0.0012
const PINCH = 0.01
/** The most that one turn of the wheel zooms, as a power of e. */
const WHEEL_MOST = 0.5
/** Radians a px. */
const TURN = 0.004
const TIP = 0.003
/** Right, up, ahead; by the place of the key, so that they lie together on every keyboard. */
const KEYS = /** @type {Record<string, [number, number, number]>} */ ({
  KeyW: [0, 0, 1],
  KeyS: [0, 0, -1],
  KeyA: [-1, 0, 0],
  KeyD: [1, 0, 0],
  KeyE: [0, 1, 0],
  KeyQ: [0, -1, 0],
  ArrowUp: [0, 0, 1],
  ArrowDown: [0, 0, -1],
  ArrowLeft: [-1, 0, 0],
  ArrowRight: [1, 0, 0],
  PageUp: [0, 1, 0],
  PageDown: [0, -1, 0],
})

/**
 * @param {HTMLElement} sky
 * @param {ReturnType<typeof view>} V
 * @param {Does} does
 * @param {(thing: Thing) => number} close from how far a thing fills the view
 * @param {AbortSignal} signal
 */
export function hands(sky, V, does, close, signal) {
  const plane = new Plane()
  const toViewer = new Vector3()
  const a = new Vector3()
  const b = new Vector3()
  const grip = new Vector3()
  /** @type {{ x: number, y: number } | undefined} */
  let was
  /** @type {{ q: { x: number, y: number }, last: { x: number, y: number }, thing: Thing | null, member: string | undefined, turn: boolean, moved: boolean, pulled: boolean } | undefined} */
  let down
  /** @type {Thing | undefined} */
  let held
  /** The timer of a finger that rests on a member. */
  let resting = 0
  /** Where each finger is. @type {Map<number, { x: number, y: number }>} */
  const fingers = new Map()
  /** @type {Set<string>} */
  const keys = new Set()
  /** What the wheel began at. It comes to the middle, away from the pointer, and stays the goal. @type {{ thing: Thing | null, x: number, y: number, last: number } | undefined} */
  let aimed

  /** @param {{ clientX: number, clientY: number }} event */
  const inSky = ({ clientX, clientY }) => {
    const { left, top } = sky.getBoundingClientRect()
    return { x: clientX - left, y: clientY - top }
  }

  /** The pointer in the plane through a thing's middle that faces the viewer. @param {{ x: number, y: number }} q @param {Thing} thing @param {Vector3} out */
  function beside({ x, y }, thing, out) {
    V.eye.getWorldDirection(toViewer).negate()
    return V.aim(x, y).intersectPlane(plane.setFromNormalAndCoplanarPoint(toViewer, thing.seenAt), out)
  }

  /** What the pointer means: the nearest thing under it or close to it. @param {{ x: number, y: number }} q */
  function meant({ x, y }) {
    /** @type {Thing | null} */
    let best = null
    let least = 1
    for (const thing of does.things()) {
      const away = Math.hypot(thing.x - x, thing.y - y) / Math.max(FINGER, thing.px)
      if (thing.seen && away < least) {
        best = thing
        least = away
      }
    }
    return best
  }

  /** @param {{ x: number, y: number }} q */
  function feel(q) {
    for (const thing of does.things()) {
      if (!thing.touch || !thing.seen || thing.px < LARGE) continue
      const here = beside(q, thing, a)
      if (here && was && !down && beside(was, thing, b)) {
        const over = Math.min(a.distanceTo(thing.seenAt), b.distanceTo(thing.seenAt)) < thing.radius * 1.05
        if (over) thing.touch.stroke(b.subVectors(a, b), toViewer)
      }
      thing.touch.near(here ? b.copy(a).sub(thing.seenAt) : null)
    }
    was = q
    does.moved()
  }

  /** The thing at the pointer or whose words are there, for the wheel. @param {{ x: number, y: number }} q @param {EventTarget | null} [on] */
  function around(q, on) {
    const named = on instanceof Node && does.things().find(({ title }) => title?.contains(on))
    if (named) return named
    /** @type {Thing | null} */
    let to = null
    let least = NEAR_WHEEL
    for (const thing of does.things()) {
      const away = Math.hypot(thing.x - q.x, thing.y - q.y) - thing.px
      if (thing.seen && away < least) {
        to = thing
        least = away
      }
    }
    return to
  }

  /** @param {number} factor @param {{ x: number, y: number }} q @param {EventTarget | null} [on] */
  function zoom(factor, q, on) {
    const now = performance.now()
    const went = !aimed || Math.hypot(q.x - aimed.x, q.y - aimed.y) > AIM_MOVES
    if (!aimed || went || now - aimed.last > WHEEL_RESTS_MS) {
      // After a rest with nothing at the pointer, the goal of before stays: it has only come to the middle.
      aimed = { thing: around(q, on) ?? (went ? null : aimed?.thing ?? null), ...q, last: now }
    }
    aimed.last = now
    const to = aimed.thing
    V.zoom(factor, { ...q, to: to && to.at, least: to ? close(to) * 0.62 : 260 })
    does.moved()
  }

  /** Two fingers: their middle shifts, their distance zooms, their slant turns. @param {{ x: number, y: number }} from @param {{ x: number, y: number }} to @param {{ x: number, y: number }} mate the finger that rests */
  function both(from, to, mate) {
    const was = { x: from.x - mate.x, y: from.y - mate.y }
    const is = { x: to.x - mate.x, y: to.y - mate.y }
    V.pull((to.x - from.x) / 2, (to.y - from.y) / 2)
    V.turn(-Math.atan2(was.x * is.y - was.y * is.x, was.x * is.x + was.y * is.y) * (V.at.slant < 0 ? -1 : 1), 0)
    zoom(Math.max(Math.hypot(is.x, is.y), 1) / Math.max(Math.hypot(was.x, was.y), 1), { x: (to.x + mate.x) / 2, y: (to.y + mate.y) / 2 })
  }

  /** @param {boolean} [tapped] a key is new */
  function go(tapped = false) {
    /** @type {[number, number, number]} */
    const way = [0, 0, 0]
    for (const key of keys) for (const i of [0, 1, 2]) way[i] += KEYS[key][i]
    V.keys(way, tapped)
    does.moved()
  }

  function letGo() {
    if (!keys.size) return
    keys.clear()
    go()
  }

  sky.addEventListener(
    'pointerdown',
    (event) => {
      if (event.button === 1 || (event.target instanceof Element && event.target.closest('a, button'))) return
      const q = inSky(event)
      const thing = meant(q)
      V.stop()
      sky.setPointerCapture(event.pointerId)
      fingers.set(event.pointerId, q)
      if (fingers.size > 1) {
        clearTimeout(resting)
        // The second finger takes the space, so the first lets its planet go.
        held?.touch?.free()
        held = undefined
        void does.carry.end(false)
        void does.shift.end()
        if (down) down.moved = true
        return
      }
      const other = event.button === 2 || event.shiftKey || event.altKey
      const finger = event.pointerType === 'touch'
      const turn = other !== finger
      const member = other ? undefined : does.carry.under(q, finger)
      down = { q, last: q, thing, member: finger ? undefined : member, turn, moved: false, pulled: false }
      // Members circle the planets: a finger near a planet's middle means the planet.
      const planet = finger && !other && thing && does.shift.takes(thing) && (!member || Math.hypot(thing.x - q.x, thing.y - q.y) < thing.px / 2 + PRESS) ? thing : undefined
      if (finger && (member || planet)) resting = window.setTimeout(() => {
        if (!down) return
        down.moved = true
        does.carry.leave()
        if (planet) {
          held = planet
          does.shift.take(planet, q, true)
        } else if (member) {
          does.carry.take(member, true)
          does.carry.move(fingers.get(event.pointerId) ?? q, false)
        }
        sky.classList.add('space-held')
        does.moved()
      }, TAKE_RESTS_MS)
      if (thing && beside(q, thing, grip)) grip.sub(thing.seenAt)
    },
    { signal },
  )
  sky.addEventListener(
    'pointermove',
    (event) => {
      const q = inSky(event)
      const last = fingers.get(event.pointerId)
      if (last) fingers.set(event.pointerId, q)
      if (last && fingers.size > 1) {
        const mate = [...fingers].find(([id]) => id !== event.pointerId)?.[1]
        if (mate) both(last, q, mate)
        return
      }
      if (down && Math.hypot(q.x - down.q.x, q.y - down.q.y) >= PRESS) down.pulled = true
      if (down?.pulled && !down.moved) {
        down.moved = true
        does.carry.leave()
        clearTimeout(resting)
        if (down.member) does.carry.take(down.member, false)
        else if (!down.turn && down.thing?.touch) {
          const { thing } = down
          if (does.shift.takes(thing)) does.shift.take(thing, down.q, false)
          if (does.shift.busy() || thing.px > LARGE) held = thing
        }
        sky.classList.add('space-held')
      }
      if (does.carry.busy()) does.carry.move(q, !!down?.pulled)
      else if (held && does.shift.move(q)) does.moved()
      else if (held) {
        if (beside(q, held, a)) {
          a.sub(grip).sub(held.at)
          const long = a.length()
          const most = held.radius * (held.px > 60 ? 1.1 : 3)
          if (long > held.radius * 0.1) a.setLength(most * (1 - Math.exp(-long / most)))
          held.touch?.hold(a)
        }
      } else if (down?.moved) {
        if (down.turn) V.turn((q.x - down.last.x) * TURN, (q.y - down.last.y) * TIP)
        else V.pull(q.x - down.last.x, q.y - down.last.y)
        down.last = q
      }
      feel(q)
      sky.classList.toggle('space-over', !!(held ?? meant(q)))
      if (event.pointerType === 'touch') return
      if (!down?.moved) does.carry.hover(q)
    },
    { signal },
  )
  for (const end of /** @type {const} */ (['pointerup', 'pointercancel'])) {
    sky.addEventListener(
      end,
      (event) => {
        fingers.delete(event.pointerId)
        clearTimeout(resting)
        const [left] = fingers.values()
        if (left) {
          // The finger that stays goes on from where it is.
          if (down) down.last = left
          return
        }
        // A finger that took a member and lifts before it pulled is a slow tap.
        const tapped = down && (!down.moved || ((does.carry.busy() || does.shift.busy()) && !down.pulled))
        const pressed = tapped && end === 'pointerup' ? down?.thing : null
        held?.touch?.free()
        held = undefined
        down = undefined
        void does.carry.end(end === 'pointerup')
        void does.shift.end(end === 'pointerup')
        sky.classList.remove('space-held')
        if (pressed) does.press(pressed)
        does.moved()
      },
      { signal },
    )
  }
  sky.addEventListener(
    'pointerleave',
    () => {
      was = undefined
      does.carry.leave()
      for (const thing of does.things()) thing.touch?.near(null)
      does.moved()
    },
    { signal },
  )
  sky.addEventListener(
    'dblclick',
    (event) => {
      const q = inSky(event)
      const spot = V.under(q.x, q.y)
      if (spot && !meant(q)) does.toward(spot)
    },
    { signal },
  )
  sky.addEventListener('contextmenu', (event) => event.preventDefault(), { signal })
  sky.addEventListener(
    'wheel',
    (event) => {
      event.preventDefault()
      const by = event.deltaY * (event.deltaMode ? LINE : 1) * (event.ctrlKey ? PINCH : WHEEL)
      zoom(Math.exp(-within(by, -WHEEL_MOST, WHEEL_MOST)), inSky(event), event.target)
    },
    { passive: false, signal },
  )
  document.addEventListener(
    'keydown',
    (event) => {
      // While Cmd is down, a Mac tells of no key that is let go.
      if (event.key === 'Meta') letGo()
      if (event.metaKey || event.ctrlKey || event.altKey || !sky.clientWidth) return
      // Escape closes an open panel first. In Safari a press there leaves the focus with the page.
      if (event.key === 'Escape' && document.querySelector(':popover-open')) return
      if (event.key === 'Escape' && (does.carry.busy() || does.shift.busy())) {
        void does.carry.end(false)
        void does.shift.end()
        held = undefined
        down = undefined
        sky.classList.remove('space-held')
        does.moved()
        return
      }
      // The keys are the space's while nothing else on the page has them.
      const { target } = event
      if (target !== document.body && !(target instanceof Node && sky.parentElement?.contains(target))) return
      const middle = V.middle()
      if (KEYS[event.code]) {
        if (!event.repeat) {
          V.stop()
          keys.add(event.code)
          go(true)
        }
      } else if (event.key === '+' || event.key === '=') zoom(LARGER, middle)
      else if (event.key === '-') zoom(1 / LARGER, middle)
      else if (event.key === '0' || event.key === 'Home') does.home()
      else if (event.key === 'Escape') does.back()
      else return
      event.preventDefault()
      does.moved()
    },
    { signal },
  )
  // A key that is let go elsewhere is let go here too.
  addEventListener('keyup', ({ code }) => { if (keys.delete(code)) go() }, { signal })
  addEventListener('blur', letGo, { signal })
  signal.addEventListener('abort', () => clearTimeout(resting))

  return {
    /** Whether a hand is on the space. */
    busy: () => !!held || !!down?.moved || does.carry.busy(),
    /** A planet that goes takes the hand's hold with it. @param {Thing} thing */
    drop(thing) {
      does.carry.drop(thing)
      does.shift.drop(thing)
      if (held === thing) held = undefined
      if (down?.thing === thing) down.thing = null
      if (aimed?.thing === thing) aimed = undefined
    },
  }
}
