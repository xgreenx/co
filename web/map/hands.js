// The map under the hand: drag, two fingers, the wheel and the keys.

import { within } from './camera.js'

/** @import { camera, Point } from './camera.js' */

const LARGER = 1.35
const KEY_STEP = 260
/** A hand that moved less has pressed, not dragged. */
const PRESS = 6
/** Only a hand that still moved when it let go sends the map gliding. */
const FRESH_MS = 60
const LINE = 30
/** @type {Record<string, [number, number]>} */
const ARROWS = { ArrowLeft: [1, 0], ArrowRight: [-1, 0], ArrowUp: [0, 1], ArrowDown: [0, -1] }

/**
 * @param {HTMLElement} sky
 * @param {ReturnType<typeof camera>} view
 * @param {AbortSignal} signal
 */
export function hands(sky, view, signal) {
  /** @type {Map<number, Point>} */
  const down = new Map()
  /** @type {Point} */
  let began = { x: 0, y: 0 }
  let dragged = false
  /** @type {{ x: number, y: number, at: number } | undefined} */
  let last

  /** @param {MouseEvent} event @returns {Point} */
  const inSky = (event) => {
    const { x, y } = sky.getBoundingClientRect()
    return { x: event.clientX - x, y: event.clientY - y }
  }

  sky.addEventListener(
    'pointerdown',
    (event) => {
      if (event.button) return
      view.stop()
      if (!down.size) {
        dragged = false
        began = inSky(event)
      }
      last = undefined
      down.set(event.pointerId, inSky(event))
    },
    { signal },
  )
  // The hand may cross what lies over the map, so its way is followed on the whole page.
  addEventListener(
    'pointermove',
    (event) => {
      const from = down.get(event.pointerId)
      if (!from) return
      const to = inSky(event)
      const other = [...down].find(([id]) => id !== event.pointerId)?.[1]
      if (!dragged) {
        if (!other && Math.hypot(to.x - began.x, to.y - began.y) < PRESS) return
        dragged = true
        sky.classList.add('map-dragged')
      }
      if (!sky.hasPointerCapture(event.pointerId)) sky.setPointerCapture(event.pointerId)
      down.set(event.pointerId, to)
      const step = { x: to.x - from.x, y: to.y - from.y }
      if (!other) {
        view.pan(step.x, step.y)
        last = { ...step, at: event.timeStamp }
        return
      }
      view.pan(step.x / 2, step.y / 2)
      const apart = Math.hypot(from.x - other.x, from.y - other.y) || 1
      const middle = { x: (to.x + other.x) / 2, y: (to.y + other.y) / 2 }
      view.zoom(Math.hypot(to.x - other.x, to.y - other.y) / apart, middle)
    },
    { signal },
  )
  for (const end of /** @type {const} */ (['pointerup', 'pointercancel'])) {
    addEventListener(
      end,
      (event) => {
        if (!down.delete(event.pointerId) || down.size) return
        sky.classList.remove('map-dragged')
        if (last && event.timeStamp - last.at < FRESH_MS) view.glide(last.x, last.y)
      },
      { signal },
    )
  }
  // A drag that ends on a planet doesn't press it.
  sky.addEventListener(
    'click',
    (event) => {
      if (!dragged || !event.detail) return
      event.preventDefault()
      event.stopPropagation()
    },
    { capture: true, signal },
  )
  sky.addEventListener(
    'wheel',
    (event) => {
      event.preventDefault()
      if (event.ctrlKey || event.metaKey) {
        return view.zoom(Math.exp(within(event.deltaY, -60, 60) * -0.01), inSky(event))
      }
      const unit = event.deltaMode ? LINE : 1
      view.pan(-event.deltaX * unit, -event.deltaY * unit)
    },
    { passive: false, signal },
  )
  sky.addEventListener(
    'keydown',
    (event) => {
      if (event.metaKey || event.ctrlKey || event.altKey) return
      const way = ARROWS[event.key]
      if (way) view.pan(way[0] * KEY_STEP, way[1] * KEY_STEP)
      else if (event.key === '+' || event.key === '=') view.zoom(LARGER)
      else if (event.key === '-') view.zoom(1 / LARGER)
      else if (event.key === '0') view.whole()
      else return
      event.preventDefault()
    },
    { signal },
  )
}

/**
 * The buttons for whoever has no wheel.
 * @param {ReturnType<typeof camera>} view
 */
export const zooms = (view) =>
  /** @type {const} */ ([
    ['−', 'Smaller', () => view.zoom(1 / LARGER)],
    ['+', 'Larger', () => view.zoom(LARGER)],
    ['Whole map', 'Whole map', view.whole],
  ])
