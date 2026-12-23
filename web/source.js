// The only file that asks for data.

/** The server ends its wait after 60 s; a longer one hangs on a network that is gone. */
const LONGEST_WAIT_MS = 75_000
/** A press is answered before its act ends. */
const PRESS_MS = 20_000

/** @import { AskedWord, Marks, Moves, Press, PressedList, ReadyList, SaidWord, Sent, Stand, Word, WordSent } from './answers.js' */

/**
 * The answer of a route; it throws when there is none. A browser that was taken out loads the page anew, which then
 * shows the door.
 * @param {string} route
 * @param {AbortSignal} signal
 */
export async function read(route, signal) {
  const answer = await fetch(`/answers/${route}`, { signal })
  if (answer.status === 403) location.reload()
  if (!answer.ok) throw new Error(`${route}: ${answer.status}`)
  return answer.json()
}

/** How far back the messages between members are read. */
const LATELY_MS = 30 * 60_000

/**
 * The open asks and the messages of the last half hour, with the moment it began.
 * @param {AbortSignal} signal
 * @returns {Promise<Moves & { since: string }>}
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

/**
 * Presses, and gives the answer; it throws when there is none.
 * @param {Sent} sent
 */
async function send(sent) {
  const answer = await fetch('/press', {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify(sent),
    signal: AbortSignal.timeout(PRESS_MS),
  })
  if (!answer.ok) throw new Error(`press: ${answer.status}`)
  return answer.json()
}

/** One button; the answer says where it stands then. @param {Press} press @returns {Promise<Stand>} */
export const press = (press) => send({ send: 'press', ...press })

/**
 * Several at once, or how a list that stopped goes on.
 * @param {Exclude<Sent, { send: 'press' | 'ask' | 'word' }>} sent
 * @returns {Promise<PressedList>}
 */
export const pressList = (sent) => send(sent)

/** The question for several, in the order they run. @param {number[]} items @returns {Promise<ReadyList>} */
export const askList = (items) => read(`press.ask?items=${items.join(',')}`, AbortSignal.timeout(PRESS_MS))

/**
 * The sentence of a word. It goes as a body: an address is kept in more places than the owner's words belong in.
 * @param {Word} word
 * @returns {Promise<AskedWord>}
 */
export const askWord = (word) => send({ send: 'ask', word })

/** The owner's word, once its sentence was read. @param {WordSent} sent @returns {Promise<SaidWord>} */
export const say = (sent) => send({ send: 'word', ...sent })
