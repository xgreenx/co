// The only file that asks for data.

/** The server ends its wait after 60 s; a longer one hangs on a network that is gone. */
const LONGEST_WAIT_MS = 75_000
/** A press is answered before its act ends, but GitHub is read first, for a list item by item; the server waits 60 s. */
const PRESS_MS = 65_000
/** Where the pass stays that goes with each press. */
const PRESS = 'press'

/** @import { AskedWord, Marks, Moves, Press, PressedList, Picked, Refused, Routes, SaidWord, Sent, Stand, Stored, Word, WordSent } from './answers.js' */

/**
 * The answer of a route; it throws when there is none. A browser whose sign-in ended loads the page anew, which
 * then shows the door.
 * @template {keyof Routes} R
 * @param {R} route
 * @param {AbortSignal} signal
 * @param {Record<string, string>} [fields] of its ask
 * @returns {Promise<Routes[R]>}
 */
export async function read(route, signal, fields = {}) {
  const query = `${new URLSearchParams(fields)}`
  const answer = await fetch(`/answers/${route}${query && `?${query}`}`, { signal })
  if (answer.status === 403) location.reload()
  if (!answer.ok) throw new Error(`${route}: ${answer.status}`)
  return answer.json()
}

/** A moment as the daemon reads it: to the second and with its offset, never with a Z. @param {string | number} at */
export const moment = (at) => new Date(at).toISOString().replace(/\.\d+Z$/, '+00:00')

/** The plan of a task, its done rows too. @param {string} task @param {AbortSignal} signal */
export const plan = (task, signal) => read('page.rows', signal, { task })

/** What was done in a task, below `before` where that is given. @param {string} task @param {string | undefined} before @param {AbortSignal} signal */
export const history = (task, before, signal) => read('page.history', signal, { task, ...(before && { before }) })

/** The deployments of a task. @param {string} task @param {AbortSignal} signal */
export const deploys = (task, signal) => read('page.deploys', signal, { task })

/** How far back the messages between members are read. */
const LATELY_MS = 30 * 60_000

/**
 * The open asks and the messages of the last half hour, with the moment it began.
 * @param {AbortSignal} signal
 * @returns {Promise<Moves & { since: string }>}
 */
export async function lately(signal) {
  const since = moment(Date.now() - LATELY_MS)
  return { ...(await read('msg.traffic', signal, { since })), since }
}

/**
 * What was said about a task, the newest first.
 * @param {string} task
 * @param {string | undefined} before the place below which the answer starts
 * @param {AbortSignal} signal
 */
export const said = (task, before, signal) =>
  read('page.talk', signal, { task, ...(before && { before }) })

/**
 * The marks as soon as one differs from those held, or the same ones when the server's wait ends.
 * @param {Marks | undefined} held
 * @param {AbortSignal} signal
 * @returns {Promise<Marks>}
 */
export function follow(held, signal) {
  const fields = Object.fromEntries(Object.entries(held ?? {}).map(([mark, at]) => [mark, `${at}`]))
  return read('page.follow', AbortSignal.any([signal, AbortSignal.timeout(LONGEST_WAIT_MS)]), fields)
}

/**
 * Presses, and gives the answer; it throws when there is none. A browser whose pass is gone signs in anew.
 * @param {Sent} sent
 */
async function send(sent) {
  const answer = await fetch('/press', {
    method: 'POST',
    headers: { 'content-type': 'application/json', 'press-pass': localStorage.getItem(PRESS) ?? '' },
    body: JSON.stringify(sent),
    signal: AbortSignal.timeout(PRESS_MS),
  })
  if (answer.status === 403) location.replace('/door.html')
  if (!answer.ok) throw new Error(`press: ${answer.status}`)
  return answer.json()
}

/** One button; the answer says where it stands then. @param {Press} press @returns {Promise<Stand | Refused>} */
export const press = (press) => send({ send: 'press', ...press })

/**
 * Several at once, or how a list that stopped goes on.
 * @param {Exclude<Sent, { send: 'press' | 'ask' | 'word' }>} sent
 * @returns {Promise<PressedList | Refused>}
 */
export const pressList = (sent) => send(sent)

/**
 * The sentence of a word. It goes as a body: an address is kept in more places than the owner's words belong in.
 * @param {Word} word @param {Picked[]} [files] that go with it
 * @returns {Promise<AskedWord>}
 */
export const askWord = (word, files = []) => send({ send: 'ask', word, ...(files.length ? { files } : {}) })

/** The owner's word, with the mark of its sentence. @param {WordSent} sent @returns {Promise<SaidWord>} */
export const say = (sent) => send({ send: 'word', ...sent })

/** A file may take minutes over a phone; the server waits ten. */
const FILE_MS = 600_000
/** Why the server keeps none, by its answer. @type {Record<number, string>} */
const NOT_KEPT = { 503: 'Other files arrive now.', 507: 'There is no room for it now.' }

/**
 * Has the server keep a file for a word; it throws when it did not arrive.
 * @param {File} file @param {AbortSignal} signal
 * @returns {Promise<Stored | Refused>}
 */
export async function keep(file, signal) {
  const answer = await fetch('/files', {
    method: 'POST',
    headers: { 'content-type': 'application/octet-stream', 'press-pass': localStorage.getItem(PRESS) ?? '' },
    body: file,
    signal: AbortSignal.any([signal, AbortSignal.timeout(FILE_MS)]),
  })
  if (answer.status === 403) location.replace('/door.html')
  const refused = NOT_KEPT[answer.status]
  if (refused) return { refused }
  if (!answer.ok) throw new Error(`files: ${answer.status}`)
  return answer.json()
}

/** A file that went with a word. @param {string} sum */
export async function bytes(sum) {
  const answer = await fetch(`/files/${sum}`, { signal: AbortSignal.timeout(FILE_MS) })
  if (answer.status === 403) location.reload()
  if (!answer.ok) throw new Error(`files: ${answer.status}`)
  return answer.blob()
}
