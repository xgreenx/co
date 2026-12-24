// What part of the map is seen: one transform on the world, and a frame only while something moves.

/** @typedef {{ x: number, y: number }} Point */

const LARGEST = 1.8
const CLOSE = 0.9
const TRIP_MS = 650

/**
 * @param {number} value
 * @param {number} least
 * @param {number} most
 */
export const within = (value, least, most) => Math.min(most, Math.max(least, value))

/**
 * @param {HTMLElement} world
 * @param {() => void} drawn runs after each change of the view
 */
export function camera(world, drawn) {
  const still = matchMedia('(prefers-reduced-motion: reduce)')
  /** Half the size of what is seen, on the screen. */
  const half = { x: 0, y: 0 }
  /** Half the size of the map, in its own units. */
  const reach = { x: 1, y: 1 }
  const at = { x: 0, y: 0, zoom: 1 }
  let frame = 0
  /** Whether somebody has chosen what is seen. */
  let chosen = false
  /** @type {((now: number) => boolean) | undefined} what moves the view; it says whether it goes on */
  let motion

  /** The zoom that shows the whole map. */
  const least = () => Math.min(1, half.x / reach.x, half.y / reach.y)

  function draw() {
    at.zoom = within(at.zoom, least(), LARGEST)
    at.x = within(at.x, -reach.x, reach.x)
    at.y = within(at.y, -reach.y, reach.y)
    const { x, y } = view.onScreen({ x: 0, y: 0 })
    world.style.transform = `translate(${x}px, ${y}px) scale(${at.zoom})`
    drawn()
  }

  /** @param {number} now */
  function step(now) {
    frame = 0
    if (motion && !motion(now)) motion = undefined
    draw()
    if (motion) ask()
  }
  const ask = () => {
    frame ||= requestAnimationFrame(step)
  }

  const view = {
    at,
    half,
    least,
    draw,
    /** @param {Point} point @returns {Point} where it is seen, from the upper left corner */
    onScreen: ({ x, y }) => ({ x: half.x + (x - at.x) * at.zoom, y: half.y + (y - at.y) * at.zoom }),
    /** The first view of the tasks: whoever moved the empty sky before them chose nothing. @param {number} zoom */
    begin(zoom) {
      chosen = false
      motion = undefined
      Object.assign(at, { x: 0, y: 0, zoom })
    },
    /** The first view in a new size, until somebody chooses another. @param {number} zoom */
    resize(zoom) {
      if (!chosen) at.zoom = zoom
    },
    /** Whether it is on its way somewhere. */
    moves: () => !!motion,
    stop() {
      motion = undefined
    },
    /**
     * Brings a point into the middle.
     * @param {Point} to
     * @param {number} [zoom]
     */
    go({ x, y }, zoom = Math.max(at.zoom, CLOSE)) {
      chosen = true
      const from = { ...at }
      const to = { x, y, zoom: within(zoom, least(), LARGEST) }
      if (still.matches) {
        motion = undefined
        Object.assign(at, to)
        return draw()
      }
      /** @type {number | undefined} */
      let began
      motion = (now) => {
        began ??= now
        const share = within((now - began) / TRIP_MS, 0, 1)
        const eased = share < 0.5 ? 4 * share ** 3 : 1 - (2 - 2 * share) ** 3 / 2
        at.x = from.x + (to.x - from.x) * eased
        at.y = from.y + (to.y - from.y) * eased
        at.zoom = from.zoom * (to.zoom / from.zoom) ** eased
        return share < 1
      }
      ask()
    },
    whole: () => view.go({ x: 0, y: 0 }, least()),
    /** @param {number} x on the screen @param {number} y */
    pan(x, y) {
      chosen = true
      motion = undefined
      at.x -= x / at.zoom
      at.y -= y / at.zoom
      ask()
    },
    /** Goes on after a hand let go, slower and slower. @param {number} x a frame, on the screen @param {number} y */
    glide(x, y) {
      if (still.matches) return
      motion = () => {
        at.x -= x / at.zoom
        at.y -= y / at.zoom
        x *= 0.92
        y *= 0.92
        return Math.hypot(x, y) > 0.3
      }
      ask()
    },
    /** @param {number} factor @param {Point} [held] the point of the screen that stays where it is */
    zoom(factor, held = half) {
      chosen = true
      motion = undefined
      const zoom = within(at.zoom * factor, least(), LARGEST)
      at.x += (held.x - half.x) * (1 / at.zoom - 1 / zoom)
      at.y += (held.y - half.y) * (1 / at.zoom - 1 / zoom)
      at.zoom = zoom
      ask()
    },
    /** @param {Point} size half of the map */
    reaches(size) {
      Object.assign(reach, size)
    },
    close: () => cancelAnimationFrame(frame),
  }
  return view
}

/** The shorter way round from one angle to another. @param {number} from @param {number} to */
export function turnTo(from, to) {
  const round = 2 * Math.PI
  return ((((to - from + Math.PI) % round) + round) % round) - Math.PI
}
