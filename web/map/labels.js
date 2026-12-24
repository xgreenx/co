// The names under the planets while these are too small to hold them: they keep their size at every zoom, and one that
// finds no free place is not shown. A voice has the name from the planet itself.

import { called, el } from '../dom.js'
import { titles } from '../space/titles.js'

/** @import { Task } from '../answers.js' */
/** @import { Title } from '../space/titles.js' */
/** @import { Box } from './names.js' */
/** @import { camera, Point } from './camera.js' */
/** @import { Place } from './places.js' */

const GAP = 3
/** How far a name under or over its planet may stand to a side of it, for one near the edge. */
const ASIDE = [0, 0.2, -0.2, 0.4, -0.4]
/** Below this width of the window a name is narrower, as `map.css` has it. */
const NARROW = '(max-width: 37.5rem)'
/** How far a wall round the sky reaches out of it. */
const WALL = 1e5

/**
 * Writes as much of a title as two lines hold, cut after a whole word; inside one only where it alone is too wide.
 * @param {HTMLElement} label @param {string} title
 */
function write(label, title) {
  /** @param {string} text */
  const fits = (text) => {
    label.textContent = text
    return label.scrollHeight <= label.clientHeight + 1 && label.scrollWidth <= label.clientWidth + 1
  }
  const words = title.split(' ')
  const letters = [...(words[0] ?? '')]
  const shorter = [
    ...words.slice(1).map((_, i) => words.slice(0, -1 - i).join(' ').replace(/[\s,:;.–-]+$/, '')),
    ...letters.slice(1).map((_, i) => letters.slice(0, -1 - i).join('')),
  ]
  if (!fits(title)) shorter.some((one) => fits(`${one}…`))
  // Wrapped lines leave the box wider than they are; the room beside them is for others.
  const lines = document.createRange()
  lines.selectNodeContents(label)
  label.style.width = `${Math.ceil(lines.getBoundingClientRect().width) + 1}px`
}

/** @param {ReturnType<typeof camera>} view @param {(task: string) => void} open */
export function labels(view, open) {
  const layer = el('div', 'map-labels')
  layer.ariaHidden = 'true'
  const narrow = matchMedia(NARROW)
  let was = narrow.matches
  /** Each name, and whether it is cut to its size: only one in sight can be. @type {Map<string, { label: HTMLElement, title: string, cut: boolean }>} */
  const all = new Map()
  const put = titles('map-unseen')

  /** @param {string} id @param {string} title */
  function make(id, title) {
    const label = el('span', 'map-label')
    label.addEventListener('click', () => open(id))
    all.get(id)?.label.remove()
    all.set(id, { label, title, cut: false })
    layer.append(label)
  }

  return {
    layer,
    /** @param {Task[]} tasks */
    update(tasks) {
      const ids = new Set(tasks.map(({ id }) => id))
      for (const [id, { label }] of all) {
        if (ids.has(id)) continue
        label.remove()
        all.delete(id)
      }
      for (const task of tasks) if (all.get(task.id)?.title !== called(task)) make(task.id, called(task))
    },
    /**
     * What waits on the owner has its name first, then what is nearest to the middle.
     * @param {{ id: string, place: Place, asks: number }[]} planets
     * @param {(Point & { radius: number })[]} round what no name covers, on the screen
     * @param {Box} covered what lies over the map
     * @param {Set<string>} flying the tasks whose planet is on its way: each has its name where it lands
     * @returns {Box[]} where the names stand
     */
    draw(planets, round, covered, flying) {
      const { half, at } = view
      if (was !== narrow.matches) for (const [id, { title }] of [...all]) make(id, title)
      was = narrow.matches
      for (const one of all.values()) {
        // On a map out of sight a name has no size yet.
        if (one.cut || !one.label.clientWidth) continue
        write(one.label, one.title)
        one.cut = true
      }
      const [w, h] = [2 * half.x, 2 * half.y]
      const walls = [
        { x: -WALL, y: -WALL, right: 0, bottom: WALL },
        { x: w, y: -WALL, right: WALL, bottom: WALL },
        { x: -WALL, y: -WALL, right: WALL, bottom: 0 },
        { x: -WALL, y: h, right: WALL, bottom: WALL },
        { x: covered.x - covered.width, y: covered.y - covered.height, right: covered.x + covered.width, bottom: covered.y + covered.height },
      ]
      const discs = round.map(({ x, y, radius }) => ({ x, y, r: radius }))
      /** @type {Title[]} */
      const names = planets
        .map(({ id, place, asks }) => ({ id, asks, ...view.onScreen(place), r: place.radius * at.zoom }))
        .sort((a, b) => Number(!!b.asks) - Number(!!a.asks) || Math.hypot(a.x - half.x, a.y - half.y) - Math.hypot(b.x - half.x, b.y - half.y))
        .flatMap(({ id, x, y, r }) => {
          const element = all.get(id)?.label
          const off = r + GAP
          const seen = !flying.has(id) && x > 0 && y > 0 && x < w && y < h
          const spots = [
            ...ASIDE.map((side) => ({ x, y: y + off, up: 0, side })),
            ...ASIDE.map((side) => ({ x, y: y - off, up: 1, side })),
            { x: x + off, y, up: 0.5, side: 1 },
            { x: x - off, y, up: 0.5, side: -1 },
          ]
          return element ? [{ element, discs, spots: seen ? spots : [] }] : []
        })
      return put(names, walls).map(({ x, y, right, bottom }) => ({ x: (x + right) / 2, y: (y + bottom) / 2, width: (right - x) / 2, height: (bottom - y) / 2 }))
    },
  }
}
