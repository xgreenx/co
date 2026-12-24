// The only file that asks for data.

/** The server ends its wait after 60 s; a longer one hangs on a network that is gone. */
const LONGEST_WAIT_MS = 75_000
/** A press is answered before its act ends, but GitHub is read first, for a list item by item; the server waits 60 s. */
const PRESS_MS = 65_000
/** Where the pass stays that goes with each press. */
const PRESS = 'press'

/** @import { AskedWord, Switched, Switching, DockerAsked, DockerWish, Freeing, ListSent, Marks, Moves, Press, PressedList, Picked, Refused, Routes, SaidWord, Sent, Stand, Stored, Word, WordSent } from './answers.js' */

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
 * Sends what the owner presses to `path`, and gives the answer; it throws when there is none. A browser whose pass is gone
 * signs in anew.
 * @param {string} path
 * @param {Sent} sent
 * @param {string} [signed] what his passkey says to it
 */
async function post(path, sent, signed) {
  const answer = await fetch(path, {
    method: 'POST',
    headers: {
      'content-type': 'application/json',
      'press-pass': localStorage.getItem(PRESS) ?? '',
      ...(signed ? { 'press-signed': signed } : {}),
    },
    body: JSON.stringify(sent),
    signal: AbortSignal.timeout(PRESS_MS),
  })
  if (answer.status === 403) location.replace('/door.html')
  if (!answer.ok) throw new Error(`press: ${answer.status}`)
  return answer.json()
}

/** What signs the presses, loaded for the first one that takes the passkey. @type {Promise<ReturnType<typeof import('./passkey.js').touches>> | undefined} */
let touch
const signs = () =>
  (touch ??= import('./passkey.js').then(
    ({ touches }) => touches((sent) => post('/press/challenge', sent)),
    (failed) => {
      touch = undefined
      throw failed
    },
  ))

/** Gets ready for a press that takes the passkey over the internet. @param {Sent} sent */
export const expectPress = (sent) => void signs().then((touch) => touch.expect(sent), () => {})

/** @param {Sent} sent @param {boolean} [passkey] whether it takes the passkey over the internet */
async function send(sent, passkey = false) {
  const signed = passkey ? await (await signs()).of(sent) : ''
  return signed === null ? { refused: 'your passkey was not shown' } : post('/press', sent, signed)
}

/**
 * One button; the answer says where it stands then.
 * @param {Press} press
 * @param {boolean} passkey
 * @returns {Promise<Stand | Refused>}
 */
export const press = (press, passkey) => send({ send: 'press', ...press }, passkey)

/**
 * Several at once, or how a list that stopped goes on.
 * @param {ListSent} sent
 * @param {boolean} passkey
 * @returns {Promise<PressedList | Refused>}
 */
export const pressList = (sent, passkey) => send(sent, passkey)

/** Deletes the kinds with these marks from the disk. @param {string[]} marks @returns {Promise<Freeing | Refused>} */
export const freeDisk = (marks) => send({ send: 'free_disk', marks })

/** @param {DockerWish['wish']} wish @returns {Promise<DockerAsked | Refused>} */
export const wishDocker = (wish) => send({ send: 'docker', wish })

/** What turns merging by itself `to`. @param {Switching['switch']} to @returns {Sent} */
const switching = (to) => ({ send: 'self_merge', switch: to })

/** Turns merging by itself on, which takes the passkey over the internet, or off. @param {Switching['switch']} to @returns {Promise<Switched | Refused>} */
export const switchMerges = (to) => send(switching(to), to === 'on')

/** Gets ready to turn it on. */
export const expectMerges = () => expectPress(switching('on'))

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
