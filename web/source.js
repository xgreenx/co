// The only file that asks for data.

/** The server ends its wait after 60 s; a longer one hangs on a network that is gone. */
const LONGEST_WAIT_MS = 75_000

/** @import { Marks, Traffic } from './answers.js' */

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

/** How far back the messages between members are read. */
const LATELY_MS = 30 * 60_000

/**
 * The open asks and the messages of the last half hour, with the moment it began.
 * @param {AbortSignal} signal
 * @returns {Promise<Traffic & { since: string }>}
 */
export async function lately(signal) {
  // The daemon reads a moment to the second and with its offset, never with a Z.
  const since = new Date(Date.now() - LATELY_MS).toISOString().replace(/\.\d+Z$/, '+00:00')
  return { ...(await read(`msg.traffic?${new URLSearchParams({ since })}`, signal)), since }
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
