// The tasks as planets round what waits on the owner, on a map larger than the screen.

import { el } from '../dom.js'
import { waiting } from '../waiting.js'
import { camera } from './camera.js'
import { edges } from './edges.js'
import { hands, zooms } from './hands.js'
import { labels } from './labels.js'
import { names } from './names.js'
import { places, SUN } from './places.js'
import { body, planet } from './planet.js'
import { small } from './small.js'

/** @import { Parts, Shape } from '../answers.js' */
/** @import { Place, Places } from './places.js' */

/** The orbits lie in a wide window and stand in a high one, however much of it the head of the page takes. */
const WIDE = 1.4
const HIGH = 0.72
/** What the first view shows beyond the innermost orbit: its planets and their signs. */
const ROUND = 150
const MARGIN = 60
/** The red sign of a planet, from its middle; in the map's own measure. */
const SIGN = 48
/** Below these zooms the names stand under the planets, the signs grow, and the words of the sun go. */
const SMALL = 0.85
const FAR = 0.62
const FARTHEST = 0.35
/** A focused planet comes into the middle when it stands nearer to the edge. */
const EDGE = 80

/**
 * @param {HTMLElement} place
 * @param {(task: string) => void} open
 * @param {HTMLElement[]} [beside] what stands over the page: the arrows keep clear of it
 * @returns {Shape}
 */
export function map(place, open, beside = []) {
  const off = new AbortController()
  const { signal } = off
  const count = el('b', '')
  const words = el('span', '')
  const sun = el('a', 'map-sun', count, words)
  sun.href = '#waits'
  sun.draggable = false
  sun.style.setProperty('--size', `${2 * SUN}px`)
  const world = el('div', 'map-world', sun)
  const sky = el('div', 'map-sky', world)
  const none = el('p', 'none quiet')
  const view = camera(world, drawn)
  const orbits = names(view)
  world.prepend(orbits.drawing)
  sky.prepend(orbits.layer)
  const under = labels(view, open)
  sky.append(under.layer)
  const arrows = edges(sky, view, beside)
  const overview = small(view)
  const corner = el(
    'div',
    'map-corner',
    el(
      'div',
      'buttons',
      ...zooms(view).map(([sign, name, press]) => {
        const button = el('button', 'button', sign)
        button.type = 'button'
        button.ariaLabel = name
        button.addEventListener('click', press)
        return button
      }),
    ),
  )
  corner.prepend(overview.drawing)
  place.classList.add('map')
  place.append(sky, ...arrows.buttons, corner, none)
  /** Comes with the first mouse or keyboard on the map; without it the map stays whole. @type {ReturnType<typeof import('./note.js').noted> | undefined} */
  let note
  const wanted = new AbortController()
  /** @param {Event} event */
  const want = (event) => {
    const mouse = event instanceof PointerEvent && event.pointerType === 'mouse'
    const keyboard = event.type === 'focusin' && event.target instanceof Element && event.target.matches(':focus-visible')
    if (!mouse && !keyboard) return
    wanted.abort()
    import('./note.js').then(({ noted }) => { if (!signal.aborted) note = noted(place, () => parts, signal) }, () => {})
  }
  for (const type of ['pointerover', 'focusin']) place.addEventListener(type, want, { signal: AbortSignal.any([signal, wanted.signal]) })
  hands(sky, view, signal)

  /** @type {Parts} */
  let parts = {}
  /** @type {Places | undefined} */
  let spread
  /** @type {Map<string, ReturnType<typeof planet>>} */
  const drawnPlanets = new Map()
  /** @type {{ id: string, place: Place, asks: number }[]} */
  let planets = []

  /** The tasks whose planet is on its way to another place. @type {Set<string>} */
  const flying = new Set()
  for (const type of /** @type {const} */ (['transitionrun', 'transitionend', 'transitioncancel']))
    world.addEventListener(type, ({ target, propertyName }) => {
      const id = target instanceof HTMLElement && propertyName === 'transform' && target.dataset.task
      if (!id) return
      if (type === 'transitionrun') flying.add(id)
      else flying.delete(id)
      drawn()
    })

  function drawn() {
    const { at, half } = view
    const small = at.zoom < SMALL
    place.classList.toggle('map-small', small)
    place.classList.toggle('map-far', at.zoom < FAR)
    place.classList.toggle('map-farthest', at.zoom < FARTHEST)
    arrows.draw(planets)
    overview.frame()
    note?.move()
    if (!half.x) return
    // The sun, the planets and the red sign at the edge of one.
    const round = [
      { x: 0, y: 0, radius: SUN },
      ...planets.flatMap(({ place: { x, y, radius }, asks }) => [
        { x, y, radius },
        ...(asks ? [{ x: x + radius * Math.SQRT1_2, y: y - radius * Math.SQRT1_2, radius: SIGN }] : []),
      ]),
    ].map((one) => ({ ...view.onScreen(one), radius: one.radius * at.zoom }))
    const over = covered()
    // The name of an orbit goes where no task has its own.
    orbits.draw(round, small ? [over, ...under.draw(planets, round, over, flying)] : [over])
  }

  /** Puts a planet behind another; one that is there already keeps the focus, and its flight where the browser can. */
  function put(/** @type {HTMLElement} */ button, /** @type {HTMLElement} */ last) {
    const next = last.nextSibling
    if (next === button) return
    if (button.isConnected && 'moveBefore' in world) return world.moveBefore(button, next)
    const focused = button === document.activeElement
    world.insertBefore(button, next)
    if (focused) button.focus({ preventScroll: true })
  }

  /** What the corner with its buttons covers of the sky. */
  function covered() {
    const width = corner.offsetWidth / 2
    const height = corner.offsetHeight / 2
    const { offsetLeft: x, offsetTop: y } = sky
    return { x: corner.offsetLeft - x + width, y: corner.offsetTop - y + height, width, height }
  }

  /** Moves the view to a place that stands outside it, at its edge or under the corner. */
  function bring(/** @type {{ x: number, y: number } | undefined} */ at) {
    if (!at) return
    const { x, y } = view.onScreen(at)
    const { half } = view
    const box = covered()
    const outside = Math.abs(x - half.x) > half.x - EDGE || Math.abs(y - half.y) > half.y - EDGE
    const under = Math.abs(x - box.x) < box.width + EDGE && Math.abs(y - box.y) < box.height + EDGE
    if (outside || under) view.go(at)
  }

  /** Puts every planet on its place; the first time, and in a new size, it also chooses the first view. */
  function lay(resized = false) {
    const { half } = view
    if (!half.x) return
    const { tasks, waits } = parts
    const shown = tasks?.tasks ?? []
    const all = waiting(waits)
    const asks = new Map(shown.map(({ id }) => [id, all.filter((wait) => wait.task === id).length]))
    const first = !spread
    const bodies = shown.map((task) => body(task, asks.get(task.id) ?? 0))
    const now = places(bodies, innerWidth < innerHeight ? HIGH : WIDE, spread)
    planets = []
    for (const [id, one] of drawnPlanets) {
      if (now.at.has(id)) continue
      one.button.remove()
      flying.delete(id)
      drawnPlanets.delete(id)
    }
    // The keyboard goes from orbit to orbit, as the tasks come.
    /** @type {HTMLElement} */
    let last = sun
    for (const task of shown) {
      const at = now.at.get(task.id)
      if (!at) continue
      const one = drawnPlanets.get(task.id) ?? planet(() => open(task.id))
      drawnPlanets.set(task.id, one)
      put(one.button, last)
      last = one.button
      const waits = asks.get(task.id) ?? 0
      one.update(task, waits, at)
      one.button.dataset.task = task.id
      planets.push({ id: task.id, place: at, asks: waits })
    }
    const outer = (now.rings.get(null) ?? 0) + MARGIN
    const reach = { x: outer * now.wide, y: outer }
    view.reaches(reach)
    orbits.update(now)
    under.update(shown)
    overview.update(planets, reach)
    if ((first || resized) && shown.length) {
      const inner = now.rings.get('now') ?? 0
      const zoom = Math.min(1, half.x / (inner * now.wide + ROUND), half.y / (inner + ROUND))
      if (first) view.begin(zoom)
      else view.resize(zoom)
    }
    // Without a task there is no first view yet.
    spread = shown.length ? now : undefined
    view.draw()
  }

  // Another view hides the map, which then has no size; it keeps the one it had.
  const sized = new ResizeObserver(() => {
    if (!sky.clientWidth) return
    view.half.x = sky.clientWidth / 2
    view.half.y = sky.clientHeight / 2
    lay(true)
  })
  sized.observe(sky)

  // The browser scrolls to what it finds or focuses; here the view moves instead.
  sky.addEventListener(
    'scroll',
    () => {
      const { scrollLeft, scrollTop } = sky
      if (!scrollLeft && !scrollTop) return
      sky.scrollTo(0, 0)
      if (!view.moves()) view.pan(-scrollLeft, -scrollTop)
    },
    { signal },
  )
  world.addEventListener(
    'focusin',
    ({ target }) => {
      if (!(target instanceof HTMLElement) || !target.matches(':focus-visible')) return
      if (target === sun) bring({ x: 0, y: 0 })
      else bring(planets.find(({ id }) => id === target.dataset.task)?.place)
    },
    { signal },
  )

  return {
    update(next) {
      parts = next
      const { tasks, waits } = parts
      const all = waiting(waits).length + (waits?.hidden ?? 0)
      count.textContent = all ? `${all}` : ''
      const wait = all === 1 ? 'waits on you' : 'wait on you'
      words.textContent = !waits ? '' : all ? wait : 'nothing waits on you'
      none.hidden = !!tasks?.tasks.length
      const reading = tasks === null ? 'The tasks have no answer now.' : 'Reading the tasks…'
      none.textContent = tasks ? 'No open task.' : reading
      lay()
      note?.update()
    },
    tell(beat) {
      place.classList.toggle('map-telling', !!beat)
      for (const [id, { button }] of drawnPlanets) button.toggleAttribute('data-told', id === beat?.task)
      const told = planets.find(({ id }) => id === beat?.task)
      // An ended task has no planet: the sun tells it.
      sun.toggleAttribute('data-told', !!beat && !told)
      if (beat) bring(told?.place ?? { x: 0, y: 0 })
    },
    close() {
      off.abort()
      sized.disconnect()
      view.close()
      place.classList.remove('map', 'map-small', 'map-far', 'map-farthest', 'map-telling')
      place.replaceChildren()
    },
  }
}
