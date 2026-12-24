// The emblem of each kind of member: one outline for all, and on it one bold sign in a colour of its own. Red is none of
// them: it marks what waits on the owner. Each is drawn on a square of 32, its edges on whole pixels at 16.

import { svg } from './svg.js'

/** The outline of all. */
export const CREST = 'M1 1H31V23L16 31L1 23Z'
/** The ground, and the rim round it. */
export const [GROUND, RIM] = ['#07120d', '#e8f3ec']
/** How wide a line of a sign is. */
export const LINE = 4

/** What a sign is made of, by what it shows: filled shapes (by even and odd) and lines with round ends. @type {Record<string, { colour: string, filled?: string, lines?: string }>} */
export const SIGILS = {
  crown: { colour: '#f3c44b', filled: 'M4 8L10 14L16 5L22 14L28 8L26 20H6ZM6 22H26V26H6Z' },
  flag: { colour: '#b99cff', filled: 'M6 5H10V27H6ZM12 6H27L22 12L27 18H12Z' },
  code: { colour: '#efe4cf', lines: 'M12 9L6 16L12 23M20 9L26 16L20 23' },
  eye: { colour: '#a9b4ba', filled: 'M3 16Q16 1 29 16Q16 31 3 16ZM16 10A6 6 0 1 0 16 22A6 6 0 1 0 16 10ZM16 13A3 3 0 1 1 16 19A3 3 0 1 1 16 13Z' },
  shield: { colour: '#5f7dff', filled: 'M16 3L27 7V16Q27 25 16 29Q5 25 5 16V7ZM16 7V25Q23 22 23 16V10Z' },
  compass: { colour: '#a9e3ff', filled: 'M16 4A4 4 0 1 0 16 12A4 4 0 1 0 16 4Z', lines: 'M16 9L8 26M16 9L24 26M11 19H21' },
  bolt: { colour: '#d6ec62', filled: 'M19 3L7 18H14L12 29L25 13H17Z' },
  launch: { colour: '#66d38a', filled: 'M16 4L26 14H20V21H12V14H6ZM6 24H26V28H6Z' },
  key: { colour: '#4bcdbb', filled: 'M11 5A6 6 0 1 0 11 17A6 6 0 1 0 11 5ZM11 9A2 2 0 1 1 11 13A2 2 0 1 1 11 9Z', lines: 'M15.5 15.5L25 25M21 21L24 18' },
  bell: { colour: '#f2a45c', filled: 'M16 4Q24 5 24 14V19L27 23H5L8 19V14Q8 5 16 4ZM12 25H20Q19 28 16 28Q13 28 12 25Z' },
  speech: { colour: '#f5a6dd', filled: 'M9 6H23Q27 6 27 10V17Q27 21 23 21H17L10 27V21H9Q5 21 5 17V10Q5 6 9 6Z' },
}

/** So few points across, the rim is thicker and the sign larger. */
const SMALL = 24

/** How an emblem of a size is laid out: the rim's width, and the sign's scale round its middle. @param {number} size */
export const laid = (size) => ({ rim: size < SMALL ? 1.6 : 1.1, scale: size < SMALL ? 0.86 : 0.78, middle: /** @type {const} */ ([16, 14.2]) })

/**
 * The emblem of a name, `size` points across; none for a name that is not here. The role's name beside it says who it is.
 * @param {string | undefined} name @param {number} size
 */
export function sigil(name, size) {
  if (name === undefined || !Object.hasOwn(SIGILS, name)) return null
  const { colour, filled, lines } = /** @type {typeof SIGILS[string]} */ (SIGILS[name])
  const { rim, scale, middle: [x, y] } = laid(size)
  return svg('svg', { class: 'sigil', viewBox: '0 0 32 32', width: size, height: size, 'aria-hidden': 'true' },
    svg('path', { d: CREST, fill: GROUND, stroke: RIM, 'stroke-opacity': 0.85, 'stroke-width': rim, 'stroke-linejoin': 'round' }),
    svg('g', { transform: `translate(${x} ${y}) scale(${scale}) translate(-16 -16)` },
      ...(filled ? [svg('path', { d: filled, fill: colour, 'fill-rule': 'evenodd' })] : []),
      ...(lines ? [svg('path', { d: lines, fill: 'none', stroke: colour, 'stroke-width': LINE, 'stroke-linecap': 'round', 'stroke-linejoin': 'round' })] : []),
    ))
}
