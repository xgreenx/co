// The only file that asks for data.

/** The server ends its wait after 60 s; a longer one hangs on a network that is gone. */
const LONGEST_WAIT_MS = 75_000

/** @import { Marks } from './answers.js' */

/**
 * The answer of a route; it throws when there is none.
 * @param {string} route
 * @param {AbortSignal} signal
 */
export async function read(route, signal) {
  const answer = await fetch(`/answers/${route}`, { signal })
  if (!answer.ok) throw new Error(`${route}: ${answer.status}`)
  return answer.json()
}

/**
 * The marks as soon as one differs from those held, or the same ones when the server's wait ends.
 * @param {Marks | undefined} held
 * @param {AbortSignal} signal
 * @returns {Promise<Marks>}
 */
export function follow(held, signal) {
  const query = held ? `?${new URLSearchParams(Object.entries(held).map(([k, v]) => [k, `${v}`]))}` : ''
  return read(`page.follow${query}`, AbortSignal.any([signal, AbortSignal.timeout(LONGEST_WAIT_MS)]))
}
