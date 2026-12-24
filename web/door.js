// The page of a browser that is not signed in: the owner shows proofs of the list here, or brings new ones. One that is signed
// in ends that here.

import { clock, el } from './dom.js'
import { bytes, given, LASTS_MS, RENEW_MS, signed, text } from './passkey.js'

/** @import { AtDoor, Brought, ProofKind, SignInStart } from './answers.js' */

/** Nothing tells a browser outside that its code was typed, so it asks this often while the code lasts. */
const AGAIN_MS = 3_000
/** The daemon asks a provider before it answers. */
const ANSWER_MS = 20_000
/** The address for new proofs. */
const NEW = '/door/new'
/** The address to sign out. */
const OUT = '/door/out'
/** What can end there, the words of its button, and what that does. */
const ENDS = /** @type {const} */ ([
  ['here', 'Sign out here', 'This browser alone.'],
  ['all', 'Sign out everywhere', 'Every browser. What was pressed in a list starts no further item.'],
  ['page', 'Close the page', 'Every browser, and nobody gets in over the internet until you have the page opened again in your chat.'],
])
/** Where every address begins that a provider sends the browser back to. */
const BACK = '/door/back/'
/** Where the pass stays that goes with each press. */
const PRESS = 'press'
/** What stays while this tab is open: whether it brings new proofs, the code it shows, and where its new passkey lies. */
const JOINS = 'joins'
const CODE = 'code'
const LIES = 'lies'

/** Where a new passkey lies, by the number of the program that made it, as that program says it. */
const MAKERS = new Map([
  ['fbfc3007154e4ecc8c0b6e020557d7bd', 'in Apple’s Passwords'],
  ['ea9b8d664d011d213ce4b6b48cb575d4', 'in Google’s password manager. Whoever has your Google account has it too: make another in Apple’s Passwords'],
  ['adce000235bcc60a648b0b25f1f05503', 'in this Chrome alone'],
])
/** Said where the browser has no passkeys at all, as one inside another app. */
const NONE_HERE = 'This browser can’t use passkeys. Open the page in Safari.'
/** Said at `/`, where only a passkey made before gets anybody in. */
const FIRST = 'No passkey yet? Ask in your chat to have the page opened for a first one.'
/** Where that number stands in what a device says of itself. */
const MAKER = [37, 53]

/** @typedef {Extract<AtDoor, { is: 'code' }>} Shown */

const place = /** @type {HTMLElement} */ (document.getElementById('door'))
/** Counts what was drawn: whatever waits for an answer stops once something else stands there. */
let turn = 0

/**
 * Sends one step to the door; none where it is refused, or nobody answers.
 * @param {string} step
 * @param {unknown} [body]
 */
async function send(step, body) {
  const signal = AbortSignal.timeout(ANSWER_MS)
  const sent = body === undefined ? '' : JSON.stringify(body)
  const answer = await fetch(`/door/${step}`, { method: 'POST', body: sent, signal }).catch(() => null)
  return answer?.ok ? answer.json().catch(() => null) : null
}

const joins = () => location.pathname === NEW

/** @type {SignInStart | null} */
let begun = null
let begunAt = 0

/** What the page needs to ask for proofs, asked for now. @returns {Promise<SignInStart | null>} */
async function start() {
  begun = /** @type {SignInStart | null} */ (await send('start', joins() ? 'join' : 'sign_in'))
  begunAt = Date.now()
  return begun
}

/** The same for a click: Safari offers a passkey for the click alone, and no more once the page asked its server. */
const ready = async () => (begun && Date.now() - begunAt < LASTS_MS ? begun : start())

/** Keeps it young enough for the next click. */
const renew = () => {
  if (begun && !document.hidden) void start()
}
setInterval(renew, RENEW_MS)
document.addEventListener('visibilitychange', renew)

/** @param {ProofKind} a @param {ProofKind} b */
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b)

/** @param {string} words @param {() => Promise<void>} act */
function button(words, act) {
  const made = el('button', 'button advise', words)
  made.type = 'button'
  made.addEventListener('click', () => {
    for (const other of place.querySelectorAll('button')) other.disabled = true
    void act()
  })
  return made
}

/**
 * The buttons of every kind of proof but those of `shown`.
 * @param {SignInStart} from
 * @param {ProofKind[]} shown
 * @returns {HTMLElement}
 */
function kinds({ providers }, shown) {
  const lacks = (/** @type {ProofKind} */ kind) => !shown.some((other) => same(kind, other))
  return el(
    'div',
    'buttons',
    ...providers.filter(({ provider }) => lacks({ account: provider })).map(({ provider, name }) => button(name, () => leave(provider))),
    ...(lacks('passkey') ? [button('Passkey', joins() ? make : show)] : []),
  )
}

/**
 * Asks for a proof.
 * @param {string} words
 * @param {ProofKind[]} [shown] the kinds that count already
 * @param {{ why?: string, next?: string }} [more] the browser's own reason, and what else helps
 * @returns {Promise<void>}
 */
async function ask(words, shown = [], { why = '', next = '' } = {}) {
  const mine = ++turn
  const from = await start()
  if (mine !== turn) return
  if (from) {
    const title = joins() ? 'New proofs' : shown.length ? 'One more' : 'Sign in'
    const lines = [el('p', 'quiet', words), el('p', 'quiet why', why), el('p', 'quiet', next)].filter((line) => line.textContent)
    return place.replaceChildren(el('h1', '', title), ...lines, kinds(from, shown))
  }
  const closed = joins()
    ? 'New proofs are taken for ten minutes after you had the page opened for them.'
    : 'The page can’t sign anybody in right now.'
  place.replaceChildren(el('h1', '', 'No answer now'), el('p', 'quiet', closed), button('Ask again', () => ask(words, shown, { why, next })))
}

/** @param {string} provider @returns {Promise<void>} */
async function leave(provider) {
  const at = /** @type {AtDoor | null} */ (await send('leave', { provider, errand: joins() ? 'join' : 'sign_in' }))
  if (at?.is !== 'leaves') return ask('That did not work.')
  if (joins()) sessionStorage.setItem(JOINS, 'yes')
  else sessionStorage.removeItem(JOINS)
  location.assign(at.to)
}

/** Shows a passkey. @returns {Promise<void>} */
async function show() {
  if (!navigator.credentials) return ask(NONE_HERE)
  const from = await ready()
  const { said, why } = from ? await signed(from.challenge) : { said: null, why: '' }
  if (!said) return ask('No passkey was shown.', [], { why, next: FIRST })
  await go(await send('passkey', said))
}

/**
 * Makes a passkey of this phone or Mac, never of another device or a security key. Each has a person's number of its own: one of the same number would take the
 * place of an earlier.
 * @returns {Promise<void>}
 */
async function make() {
  if (!navigator.credentials) return ask(NONE_HERE)
  const from = await ready()
  const user = { id: crypto.getRandomValues(new Uint8Array(16)), name: 'Tasks', displayName: 'Tasks' }
  /** @type {CredentialCreationOptions} */
  const options = from
    ? {
        publicKey: {
          challenge: bytes(from.challenge),
          rp: { id: location.hostname, name: 'Tasks' },
          user,
          pubKeyCredParams: [{ type: 'public-key', alg: -7 }],
          authenticatorSelection: { authenticatorAttachment: 'platform', residentKey: 'required', userVerification: 'required' },
        },
      }
    : {}
  const { used: made, why } = from ? await given(() => navigator.credentials.create(options)) : { used: null, why: '' }
  const said = /** @type {AuthenticatorAttestationResponse | undefined} */ (made?.response)
  const key = said?.getPublicKey()
  if (!made || !said || !key) return ask('No passkey was made.', [], { why })
  const device = said.getAuthenticatorData()
  const maker = [...new Uint8Array(device.slice(...MAKER))].map((byte) => byte.toString(16).padStart(2, '0')).join('')
  sessionStorage.setItem(LIES, MAKERS.get(maker) ?? 'of a program that this page does not know')
  const told = { client: text(said.clientDataJSON), device: text(device) }
  await go(await send('new-passkey', { passkey: { number: text(made.rawId), key: text(key) }, told }))
}

/** What the page shows after a step. @param {AtDoor | null} at @returns {Promise<void>} */
async function go(at) {
  switch (at?.is) {
    case 'in':
      sessionStorage.clear()
      localStorage.setItem(PRESS, at.press)
      // Where the page stood at `/`, its place in the address stays.
      return location.pathname === '/' ? location.reload() : location.replace('/')
    case 'one_more':
      return ask(`That counts until ${clock(new Date(at.until))}. Show one of another kind.`, at.shown)
    case 'code':
      sessionStorage.setItem(CODE, JSON.stringify(at))
      return wait(at)
    default:
      return ask(joins() ? 'That was not taken.' : 'That did not sign you in.')
  }
}

/** @param {Brought} brought @param {SignInStart | null} from */
function named({ kind, called }, from) {
  if (kind === 'passkey') return `A passkey ${sessionStorage.getItem(LIES) ?? ''}`.trim()
  const { name = kind.account } = from?.providers.find(({ provider }) => provider === kind.account) ?? {}
  return called ? `${name}: ${called}` : name
}

/**
 * Shows the code and what it stands for, until somebody typed it or it has run out.
 * @param {Shown} shown
 * @returns {Promise<void>}
 */
async function wait({ code, brought, until }) {
  const mine = ++turn
  const from = await start()
  if (mine !== turn) return
  place.replaceChildren(
    el('h1', '', 'Type this code in the chat where you had the page opened'),
    el('p', 'code', code),
    el('ul', '', ...brought.map((one) => el('li', '', named(one, from)))),
    el('p', 'quiet', `It stands for exactly these: type it only if each is yours. By hand, until ${clock(new Date(until))}; a pasted code does not count. This page then opens by itself.`),
    ...(from ? [el('p', 'quiet', 'Or bring one more first, which gives a new code:'), kinds(from, brought.map(({ kind }) => kind))] : []),
  )
  for (;;) {
    const at = /** @type {AtDoor | null} */ (await send('joins'))
    if (mine !== turn) return
    if (at?.is === 'in') return go(at)
    if (at?.is === 'gone') {
      sessionStorage.removeItem(CODE)
      return ask('That code has run out, and nothing it stood for was taken.')
    }
    await new Promise((again) => setTimeout(again, AGAIN_MS))
    if (mine !== turn) return
  }
}

/** Offers what can end. @param {string} words */
function out(words) {
  const back = el('a', '', 'Back to the page')
  back.href = '/'
  const each = ENDS.map(([ends, name, does]) => el('div', '', button(name, () => end(ends)), el('p', 'quiet', does)))
  place.replaceChildren(el('h1', '', 'Sign out'), ...(words ? [el('p', 'quiet', words)] : []), ...each, back)
}

/** @param {typeof ENDS[number][0]} ends */
async function end(ends) {
  const at = /** @type {AtDoor | null} */ (await send('out', ends))
  if (at?.is !== 'out' && at?.is !== 'gone') return out('That did not work.')
  localStorage.removeItem(PRESS)
  const again = el('a', '', 'Sign in again')
  again.href = '/'
  if (at.is === 'gone') {
    const why = 'This browser is signed in no more, so nothing was ended now. Sign in, then do it again.'
    return place.replaceChildren(el('h1', '', 'Nothing was ended'), el('p', 'quiet', why), again)
  }
  const undone = ends === 'page' ? 'open the page again' : 'undo it'
  const lacks = `It isn’t written down yet, so a restart would ${undone}. It is tried again by itself.`
  const title = el('h1', '', ends === 'page' ? 'The page is closed' : 'Signed out')
  place.replaceChildren(title, ...(at.written ? [] : [el('p', 'quiet', lacks)]), again)
}

if (location.pathname === OUT) {
  out('')
} else if (location.pathname.startsWith(BACK)) {
  const back = new URLSearchParams(location.search)
  // The provider's code stands in the address: it leaves there before anything else happens.
  history.replaceState(null, '', sessionStorage.getItem(JOINS) ? NEW : '/')
  const [state, code] = [back.get('state'), back.get('code')]
  void go(state && code ? await send('back', { state, code }) : null)
} else {
  const shown = joins() && sessionStorage.getItem(CODE)
  void (shown ? wait(JSON.parse(shown)) : ask(''))
}
