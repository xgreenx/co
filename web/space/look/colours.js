// The colours that the sky and the sun may have, in linear light. Red is none of them: it is for what waits on the owner.

/**
 * @typedef {readonly [number, number, number]} Colour
 * @typedef {{ name: string, tones: readonly Colour[], second: readonly [number, number] }} SkyColours tones: the ground, thin
 *   haze, the body of a cloud, its bright edge, a neighbouring hue and a second one; second: how much of the last, far and near
 * @typedef {{ sky: keyof typeof SKIES, sun: keyof typeof SUNS, self: boolean, decisions: boolean, notes: boolean }} Colours self: they change by themselves; decisions, notes: whether each shows as a star, or as a crystal
 */

export const SKIES = /** @satisfies {Record<string, SkyColours>} */ ({
  blue: {
    name: 'Blue',
    tones: [[0.0007, 0.0013, 0.0062], [0.01, 0.03, 0.125], [0.022, 0.125, 0.46], [0.19, 0.6, 1.05], [0.006, 0.25, 0.33], [0.15, 0.045, 0.56]],
    second: [0.5, 0.34],
  },
  magenta: {
    name: 'Magenta',
    tones: [[0.0038, 0.0004, 0.0066], [0.085, 0.004, 0.105], [0.4, 0.01, 0.47], [1.15, 0.11, 1.05], [0.44, 0.008, 0.17], [0.045, 0.04, 0.52]],
    second: [0.8, 0.55],
  },
  emerald: {
    name: 'Emerald',
    tones: [[0.0004, 0.0024, 0.003], [0.004, 0.055, 0.05], [0.01, 0.27, 0.17], [0.3, 1.05, 0.56], [0.012, 0.23, 0.3], [0.03, 0.08, 0.4]],
    second: [0.6, 0.45],
  },
  amber: {
    name: 'Amber',
    tones: [[0.003, 0.0012, 0.0022], [0.08, 0.026, 0.018], [0.42, 0.13, 0.028], [1.2, 0.56, 0.17], [0.3, 0.05, 0.11], [0.04, 0.09, 0.33]],
    second: [0.7, 0.5],
  },
  violet: {
    name: 'Violet',
    tones: [[0.0018, 0.0008, 0.0075], [0.036, 0.012, 0.14], [0.15, 0.042, 0.56], [0.62, 0.33, 1.2], [0.04, 0.11, 0.52], [0.42, 0.03, 0.33]],
    second: [0.6, 0.45],
  },
  silver: {
    name: 'Silver',
    tones: [[0.0014, 0.0018, 0.0034], [0.024, 0.032, 0.052], [0.13, 0.165, 0.235], [0.72, 0.8, 0.94], [0.07, 0.15, 0.19], [0.15, 0.1, 0.2]],
    second: [0.5, 0.4],
  },
})

export const SUNS = /** @satisfies {Record<string, { name: string, light: Colour }>} */ ({
  blue: { name: 'Blue', light: [0.6, 0.8, 1] },
  gold: { name: 'Gold', light: [1, 0.74, 0.42] },
  white: { name: 'White', light: [1, 0.96, 0.9] },
  rose: { name: 'Rose', light: [1, 0.64, 0.93] },
  jade: { name: 'Jade', light: [0.5, 1, 0.74] },
  violet: { name: 'Violet', light: [0.8, 0.62, 1] },
})

const KEY = 'space-colours'

/** @template {object} T @param {T} all @param {unknown} id @param {keyof T} usual @returns {keyof T} */
const known = (all, id, usual) => (typeof id === 'string' && Object.hasOwn(all, id) ? /** @type {keyof T} */ (id) : usual)

/** What this browser keeps as the owner's choice. @returns {Colours} */
export function chosen() {
  /** @type {{ sky?: unknown, sun?: unknown, self?: unknown, decisions?: unknown, notes?: unknown } | null} */
  let kept = null
  try {
    kept = JSON.parse(localStorage.getItem(KEY) ?? 'null')
  } catch {
    // A browser that keeps nothing shows the usual colours.
  }
  return { sky: known(SKIES, kept?.sky, 'blue'), sun: known(SUNS, kept?.sun, 'blue'), self: kept?.self === true, decisions: kept?.decisions !== false, notes: kept?.notes !== false }
}

/** @param {Colours} colours */
export function keep(colours) {
  try {
    localStorage.setItem(KEY, JSON.stringify(colours))
  } catch {
    // They hold until the page closes.
  }
}
