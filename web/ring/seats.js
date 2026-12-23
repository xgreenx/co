// Where each member sits: beside those it has most to do with, and by nothing else.

/** @typedef {{ x: number, y: number, right: boolean }} Seat */

/** The height of a seat: a finger's width. */
const ROW = 44
/** Below this width the owner stands above the ring, no longer in it. */
const NARROW = 640
/** The steps between seats grow to this where few sit. */
const WIDEST_ROW = 130
/** From a ball's middle to its name, and as much again of air behind it. */
const BESIDE = 26
/** The ring's radius at least, however long the names. */
const LEAST_RADIUS = 48

/** @param {Map<string, number> | undefined} row */
export const load = (row) => [...(row?.values() ?? [])].reduce((sum, by) => sum + by, 0)

/**
 * The members in the order they sit, from the owner's one side round to the other. The busiest is seated first, then
 * at either end whoever has most to do with the one there, so the quiet ones come to sit beside the owner.
 * @param {string[]} names
 * @param {Map<string, Map<string, number>>} ties
 */
export function order(names, ties) {
  const left = [...names].sort((a, b) => load(ties.get(b)) - load(ties.get(a)) || (a < b ? -1 : 1))
  /** @type {string[]} */
  const seated = left.splice(0, 1)
  /** @param {string | undefined} end */
  const next = (end) => {
    const row = ties.get(end ?? '')
    let best = 0
    left.forEach((name, i) => {
      if ((row?.get(name) ?? 0) > (row?.get(left[best]) ?? 0)) best = i
    })
    return { best, by: row?.get(left[best]) ?? 0 }
  }
  for (let turn = 0; left.length; turn++) {
    const first = next(seated[0])
    const last = next(seated.at(-1))
    if (first.by === last.by ? turn % 2 : first.by > last.by) seated.unshift(...left.splice(first.best, 1))
    else seated.push(...left.splice(last.best, 1))
  }
  return seated
}

/**
 * The seats of `count` members on a width, and the radius of the largest ball. Those of one side stand at even steps down, so no two names meet.
 * @param {number} count
 * @param {number} width
 * @param {number} least the height the ring fills at least
 * @param {number} widest the width of the longest name
 */
export function seats(count, width, least, widest) {
  const rows = Math.ceil(count / 2)
  const top = width < NARROW ? 118 : 60
  const step = Math.max(ROW, Math.min(WIDEST_ROW, (least - top) / Math.max(rows, 1)))
  const middle = width / 2
  const radius = Math.max(LEAST_RADIUS, Math.min(430, middle - BESIDE - widest))
  /** @type {Seat[]} */
  const places = []
  for (let i = 0; i < count; i++) {
    const right = i < rows
    const row = right ? i : count - 1 - i
    const slope = (2 * row + 1 - rows) / (rows + 1)
    const out = radius * Math.sqrt(1 - slope * slope)
    places.push({ x: middle + (right ? out : -out), y: top + step * (row + 0.5), right })
  }
  return { places, owner: { x: middle, y: 52 }, height: top + step * rows + 8, largest: width < NARROW ? 12 : 17, room: middle - radius - BESIDE }
}
