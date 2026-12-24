// Where the parts of a big task stand round its star. What is done lies on the inmost rings, then what can begin, then
// what waits for that, a ring for each step. The places follow from the parts alone, so a part moves only when its own
// step changes.

/**
 * @typedef {'done' | 'held' | 'free' | 'blocked'} State free: nobody has it and nothing holds it up
 * @typedef {{ id: string, after: string[], state: State }} Part after: the parts of this task that come first
 * @typedef {{ angle: number, far: number, radius: number }} Place
 */

export const STAR = 90
const FIRST = 270
/** From one ring to the next, how large a part is, and the free space beside it for its words. */
const OPEN = { step: 180, radius: 52, beside: 150 }
const DONE = { step: 84, radius: 22, beside: 26 }
/** Behind the outermost ring. */
const EDGE = 120
/** Each ring starts turned from the one before, so that nothing stands in a row. */
const TURN = 2.4

/** How many open parts come one after the other before each open part. @param {Part[]} open @returns {Map<string, number>} */
export function steps(open) {
  const known = new Map(open.map((part) => [part.id, part]))
  /** @type {Map<string, number>} */
  const found = new Map()
  /** @param {Part} part @returns {number} */
  const step = (part) => {
    const had = found.get(part.id)
    if (had !== undefined) return had
    // One that waits for itself through others starts at the inmost ring.
    found.set(part.id, 0)
    const before = part.after.flatMap((id) => known.get(id) ?? [])
    const mine = before.length ? 1 + Math.max(...before.map(step)) : 0
    found.set(part.id, mine)
    return mine
  }
  open.forEach(step)
  return found
}

/** @param {Part[]} parts @returns {{ places: Map<string, Place>, rings: number[], reach: number }} */
export function arrange(parts) {
  /** @type {Map<string, Place>} */
  const places = new Map()
  /** @type {number[]} */
  const rings = []
  /** @param {Part[]} group @param {typeof OPEN} size */
  function put(group, { step, radius, beside }) {
    for (let from = 0; from < group.length; ) {
      const last = rings.at(-1)
      const far = last === undefined ? FIRST : last + step
      const on = group.slice(from, from + Math.max(1, Math.floor((2 * Math.PI * far) / (2 * radius + beside))))
      on.forEach(({ id }, i) => places.set(id, { angle: rings.length * TURN + (2 * Math.PI * i) / on.length, far, radius }))
      rings.push(far)
      from += on.length
    }
  }
  const open = parts.filter(({ state }) => state !== 'done')
  put(parts.filter(({ state }) => state === 'done'), DONE)
  const step = steps(open)
  for (let at = 0; at <= Math.max(0, ...step.values()); at++) put(open.filter(({ id }) => step.get(id) === at), OPEN)
  return { places, rings, reach: (rings.at(-1) ?? FIRST) + EDGE }
}
