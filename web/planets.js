// The kinds of planets: their colours, and which one a task is.

/**
 * The colours of a card on the kind's planet: `base` the ground, `lit` where it is lit, `glass` its tint, `edge` the
 * line at its edge, `glow` the light that runs around, `bright` what is done, `quiet` small words.
 * @typedef {Record<'base' | 'lit' | 'glass' | 'edge' | 'glow' | 'bright' | 'quiet', string>} Colours
 */

/** @typedef {'cracked' | 'ocean' | 'violet' | 'gas' | 'ice' | 'swirl'} Kind */

/** @type {Record<Kind, Colours>} */
export const COLOURS = {
  cracked: { base: '#180903', lit: '#7a3310', glass: '#ffe0c8', edge: '#ffd0a3', glow: '#ff7a24', bright: '#ffbd73', quiet: '#f6dcc6' },
  ocean: { base: '#030e20', lit: '#104a8c', glass: '#cfe6ff', edge: '#b5dcff', glow: '#3a92ff', bright: '#8fcdff', quiet: '#cfe2f6' },
  violet: { base: '#10071e', lit: '#4f2490', glass: '#ead9ff', edge: '#e0c4ff', glow: '#a058ff', bright: '#d8b4ff', quiet: '#e3d6f5' },
  gas: { base: '#171007', lit: '#6e5128', glass: '#fff0d6', edge: '#ffe6bd', glow: '#e2b068', bright: '#ffe0a3', quiet: '#efe2cb' },
  ice: { base: '#06141a', lit: '#1d5a70', glass: '#e0f7ff', edge: '#d0f5ff', glow: '#80dcf5', bright: '#c4f3ff', quiet: '#d8e8ee' },
  swirl: { base: '#03140c', lit: '#0a5c3c', glass: '#c4f7dd', edge: '#b5ffd8', glow: '#4dffa0', bright: '#a9ffd2', quiet: '#cdebdb' },
}

/** A kind more would give most tasks another planet: the list stays at these six. */
const KINDS = /** @type {Kind[]} */ (Object.keys(COLOURS))

/** The kind of a task's planet: always the same one, and near ids give no pattern. @param {string} id */
export function kind(id) {
  let mixed = 0x811c9dc5
  for (const letter of id) mixed = Math.imul(mixed ^ letter.charCodeAt(0), 0x01000193)
  mixed = Math.imul(mixed ^ (mixed >>> 15), 0x2c1b3c6d)
  return /** @type {Kind} */ (KINDS[((mixed ^ (mixed >>> 13)) >>> 0) % KINDS.length])
}
