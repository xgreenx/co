// What the pointer, the wheel and the keyboard do: the space is walked, and a planet that is close is stroked and pulled.

import { Plane, Vector3 } from '../three/three.js'
import { within } from '../map/camera.js'

/** @import { view, Spot } from './view.js' */
/** @import { touch } from './touch.js' */
/**
 * @typedef {object} Thing the sun or a planet
 * @property {Vector3} at its place, without what the hand does to it
 * @property {Vector3} seenAt where it is drawn
 * @property {number} radius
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
 */

const PRESS = 6
/** From this radius on the screen a planet is large enough for the hand. */
const LARGE = 14
const FINGER = 20
const NEAR_WHEEL = 60
/** A wheel that rests this long, or a pointer that goes this far, px, aims anew. */
const WHEEL_RESTS_MS = 500
const AIM_MOVES = 8
const LARGER = 1.5
const LINE = 30
const WHEEL = 0.0032
const PINCH = 0.012
const WAY = 90
const ARROWS = /** @type {Record<string, [number, number]>} */ ({
  ArrowLeft: [WAY, 0],
  ArrowRight: [-WAY, 0],
  ArrowUp: [0, WAY],
  ArrowDown: [0, -WAY],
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
  /** @type {{ q: { x: number, y: number }, last: { x: number, y: number }, thing: Thing | null, turn: boolean, ground: Spot | null, moved: boolean } | undefined} */
  let down
  /** @type {Thing | undefined} */
  let held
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

  sky.addEventListener(
    'pointerdown',
    (event) => {
      if (event.button === 1 || (event.target instanceof Element && event.target.closest('a, button'))) return
      const q = inSky(event)
      const thing = meant(q)
      V.stop()
      sky.setPointerCapture(event.pointerId)
      const turn = event.button === 2 || event.shiftKey || event.altKey
      down = { q, last: q, thing, turn, ground: V.under(q.x, q.y), moved: false }
      if (thing && beside(q, thing, grip)) grip.sub(thing.seenAt)
    },
    { signal },
  )
  sky.addEventListener(
    'pointermove',
    (event) => {
      const q = inSky(event)
      if (down && !down.moved && Math.hypot(q.x - down.q.x, q.y - down.q.y) >= PRESS) {
        down.moved = true
        if (!down.turn && down.thing?.touch && down.thing.px > LARGE) held = down.thing
        sky.classList.add('space-held')
      }
      if (held) {
        if (beside(q, held, a)) {
          a.sub(grip).sub(held.at)
          const long = a.length()
          const most = held.radius * (held.px > 60 ? 1.1 : 3)
          if (long > held.radius * 0.1) a.setLength(most * (1 - Math.exp(-long / most)))
          held.touch?.hold(a)
        }
      } else if (down?.moved) {
        if (down.turn) V.turn((q.x - down.last.x) * 0.005, (q.y - down.last.y) * 0.004)
        else V.drag(down.ground, q.x, q.y)
        down.last = q
      }
      feel(q)
      sky.classList.toggle('space-over', !!(held ?? meant(q)))
    },
    { signal },
  )
  for (const end of /** @type {const} */ (['pointerup', 'pointercancel'])) {
    sky.addEventListener(
      end,
      () => {
        const pressed = down && !down.moved && end === 'pointerup' ? down.thing : null
        held?.touch?.free()
        held = undefined
        down = undefined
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
      const by = within(event.deltaY * (event.deltaMode ? LINE : 1), -120, 120)
      zoom(Math.exp(-by * (event.ctrlKey ? PINCH : WHEEL)), inSky(event), event.target)
    },
    { passive: false, signal },
  )
  sky.addEventListener(
    'keydown',
    (event) => {
      if (event.metaKey || event.ctrlKey || event.altKey) return
      const middle = { x: V.size.w / 2, y: V.size.h / 2 }
      const way = ARROWS[event.key]
      if (way) {
        V.stop()
        V.drag(V.under(middle.x, middle.y), middle.x + way[0], middle.y + way[1])
      } else if (event.key === '+' || event.key === '=') zoom(LARGER, middle)
      else if (event.key === '-') zoom(1 / LARGER, middle)
      else if (event.key === '0') does.home()
      else if (event.key === 'Escape') does.back()
      else return
      event.preventDefault()
      does.moved()
    },
    { signal },
  )

  return {
    /** Whether a hand is on the space. */
    busy: () => !!held || !!down?.moved,
    /** While the space travels, the hand keeps the point it took. @param {number} x @param {number} z */
    shift(x, z) {
      if (!down?.ground) return
      down.ground.x += x
      down.ground.z += z
    },
    /** A planet that goes takes the hand's hold with it. @param {Thing} thing */
    drop(thing) {
      if (held === thing) held = undefined
      if (down?.thing === thing) down.thing = null
      if (aimed?.thing === thing) aimed = undefined
    },
  }
}
