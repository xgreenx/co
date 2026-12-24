// The owner's passkey: what it signs for a sign-in or a press.

/** @import { Sent } from './answers.js' */

/** What a passkey signs is good for two minutes: the page asks for another after one. */
export const RENEW_MS = 60_000
export const LASTS_MS = 100_000
/** The most presses that a challenge is kept for. */
const MOST = 8

/** @param {ArrayBuffer | Uint8Array} bytes */
export const text = (bytes) =>
  btoa(String.fromCharCode(...new Uint8Array(bytes))).replaceAll('+', '-').replaceAll('/', '_').replace(/=+$/, '')

/** @param {string} written */
export const bytes = (written) =>
  Uint8Array.from(atob(written.replaceAll('-', '+').replaceAll('_', '/')), (letter) => letter.charCodeAt(0))

/**
 * What a passkey says to `challenge`; null where none was shown. The browser offers those of this page by itself.
 * @param {string} challenge
 */
export async function signed(challenge) {
  /** @type {CredentialRequestOptions} */
  const options = { publicKey: { challenge: bytes(challenge), rpId: location.hostname, userVerification: 'required' } }
  const used = /** @type {PublicKeyCredential | null} */ (await navigator.credentials.get(options).catch(() => null))
  if (!used) return null
  const said = /** @type {AuthenticatorAssertionResponse} */ (used.response)
  const told = { client: text(said.clientDataJSON), device: text(said.authenticatorData) }
  return { number: text(used.rawId), told, signature: text(said.signature) }
}

/**
 * The passkey's word for presses. Safari offers a passkey for the click alone, and no more once the page asked its server,
 * so what it signs is asked for as soon as a press can come.
 * @param {(sent: Sent) => Promise<string | null>} ask what the passkey signs for a press; null where a click is enough
 */
export function touches(ask) {
  /** @type {Map<string, { sent: Sent, at: number, asked: Promise<string | null> }>} */
  const held = new Map()

  /** @param {Sent} sent */
  function fetch(sent) {
    const asked = ask(sent)
    const key = JSON.stringify(sent)
    // An answer that failed is asked for again at the click.
    asked.catch(() => held.delete(key))
    held.set(key, { sent, at: Date.now(), asked })
    for (const old of [...held.keys()].slice(0, -MOST)) held.delete(old)
    return asked
  }

  const renew = () => {
    if (!document.hidden) for (const { sent } of [...held.values()]) void fetch(sent).catch(() => {})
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
      if (!held.has(JSON.stringify(sent))) void fetch(sent).catch(() => {})
    },
    /**
     * What goes with `sent` now that it is pressed: empty where a click is enough, null where no passkey was shown.
     * @param {Sent} sent
     */
    async of(sent) {
      const key = JSON.stringify(sent)
      const kept = held.get(key)
      const challenge = await (kept && Date.now() - kept.at < LASTS_MS ? kept.asked : ask(sent))
      held.delete(key)
      if (challenge === null) return ''
      const said = await signed(challenge)
      return said && text(new TextEncoder().encode(JSON.stringify(said)))
    },
  }
}
