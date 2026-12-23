// The only file that asks for data.

/** The server ends its wait after 60 s; a longer one hangs on a network that is gone. */
const LONGEST_WAIT_MS = 75_000
/** A press is answered before its act ends. */
const PRESS_MS = 20_000

/** @import { Day, Marks, Moves, Press, Stand } from './answers.js' */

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

/** How many answers one reading of the events takes at most. */
const MOST_READS = 5

/**
 * What happened since a moment; `next` is set where there is more.
 * @param {string} since
 * @param {AbortSignal} signal
 * @returns {Promise<Day>}
 */
export async function happened(since, signal) {
  /** @type {Day} */
  let all = { events: [], unread: 0, next: moment(since) }
  for (let i = 0; i < MOST_READS && all.next; i++) {
    /** @type {Day} */
    const day = await read(`page.day?${new URLSearchParams({ since: all.next })}`, signal)
    all = { ...day, events: [...all.events, ...day.events] }
  }
  return all
}

/** A moment as the daemon reads it: to the second and with its offset, never with a Z. @param {string | number} at */
const moment = (at) => new Date(at).toISOString().replace(/\.\d+Z$/, '+00:00')

/** How far back the messages between members are read. */
const LATELY_MS = 30 * 60_000

/**
 * The open asks and the messages of the last half hour, with the moment it began.
 * @param {AbortSignal} signal
 * @returns {Promise<Moves & { since: string }>}
 */
export async function lately(signal) {
  const since = moment(Date.now() - LATELY_MS)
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

/**
 * Presses a button, and says where it stands then; it throws when nobody answers.
 * @param {Press} sent
 * @returns {Promise<Stand>}
 */
export async function press(sent) {
  const answer = await fetch('/press', {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify(sent),
    signal: AbortSignal.timeout(PRESS_MS),
  })
  if (!answer.ok) throw new Error(`press: ${answer.status}`)
  return answer.json()
}
