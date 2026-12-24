// The owner's passkey: what it signs for a sign-in or a press.

/** @import { Sent } from './answers.js' */

/** What a passkey signs is good for two minutes: the page asks for another after one. */
export const RENEW_MS = 60_000
export const LASTS_MS = 100_000
/** The most presses that a challenge is kept for: each is asked for anew every minute. */
const MOST = 8

/** @param {ArrayBuffer | Uint8Array} bytes */
export const text = (bytes) =>
  btoa(String.fromCharCode(...new Uint8Array(bytes))).replaceAll('+', '-').replaceAll('/', '_').replace(/=+$/, '')

/** @param {string} written */
export const bytes = (written) =>
  Uint8Array.from(atob(written.replaceAll('-', '+').replaceAll('_', '/')), (letter) => letter.charCodeAt(0))

/**
 * The passkey that the browser gives for `ask`, or its own reason why it gives none.
 * @param {() => Promise<Credential | null>} ask
 */
export async function given(ask) {
  try {
    return { used: /** @type {PublicKeyCredential | null} */ (await ask()), why: '' }
  } catch (error) {
    return { used: null, why: String(error) }
  }
}

/**
 * What a passkey says to `challenge`; none where none was shown, with the browser's reason. The browser offers those of
 * this page by itself.
 * @param {string} challenge
 */
export async function signed(challenge) {
  /** @type {CredentialRequestOptions} */
  const options = { publicKey: { challenge: bytes(challenge), rpId: location.hostname, userVerification: 'required' } }
  const { used, why } = await given(() => navigator.credentials.get(options))
  if (!used) return { said: null, why }
  const answer = /** @type {AuthenticatorAssertionResponse} */ (used.response)
  const told = { client: text(answer.clientDataJSON), device: text(answer.authenticatorData) }
  return { said: { number: text(used.rawId), told, signature: text(answer.signature) }, why }
}

/**
 * The passkey's word for presses. Safari offers a passkey for the click alone, and no more once the page asked its server,
 * so what it signs is asked for as soon as a press can come.
 * @param {(sent: Sent) => Promise<string | null>} ask what the passkey signs for a press; null where a click is enough
 */
export function touches(ask) {
  /** What was asked for, by what it is for, the one asked last at the end. @type {Map<string, { sent: Sent, at: number, asked: Promise<string | null> }>} */
  const held = new Map()
  /** What a click is enough for. @type {Set<string>} */
  const clicks = new Set()
  /** What gave way to newer ones: asked for at the click alone, or each draw would ask for all of them. @type {Set<string>} */
  const late = new Set()

  /** Asks for what goes with `sent`, and keeps it. @param {string} key @param {Sent} sent */
  async function fetch(key, sent) {
    const entry = { sent, at: Date.now(), asked: ask(sent) }
    // What is held serves a click until the new one is there.
    if (!held.has(key)) held.set(key, entry)
    for (const old of [...held.keys()].slice(0, -MOST)) {
      held.delete(old)
      late.add(old)
    }
    const challenge = await entry.asked.catch(() => undefined)
    const kept = held.get(key)
    if (challenge === null) {
      clicks.add(key)
      held.delete(key)
    } else if (challenge && kept && kept.at < entry.at) held.set(key, entry)
    // One that failed is asked for again, at the next draw or the click.
    else if (!challenge && kept === entry) held.delete(key)
  }

  const renew = () => {
    if (!document.hidden) for (const [key, { sent }] of [...held]) void fetch(key, sent)
  }
  let renews = false

  return {
    /** Asks for what goes with `sent`, which the owner can press now. @param {Sent} sent */
    expect(sent) {
      if (!renews) {
        renews = true
        setInterval(renew, RENEW_MS)
        document.addEventListener('visibilitychange', renew)
      }
      const key = JSON.stringify(sent)
      if (![held, clicks, late].some((known) => known.has(key))) void fetch(key, sent)
    },
    /**
     * What goes with `sent` now that it is pressed: empty where a click is enough, null where no passkey was shown.
     * @param {Sent} sent
     */
    async of(sent) {
      const key = JSON.stringify(sent)
      if (clicks.has(key)) return ''
      const kept = held.get(key)
      held.delete(key)
      late.delete(key)
      const challenge = await (kept && Date.now() - kept.at < LASTS_MS ? kept.asked : ask(sent))
      if (challenge === null) return ''
      const { said } = await signed(challenge)
      return said && text(new TextEncoder().encode(JSON.stringify(said)))
    },
  }
}
