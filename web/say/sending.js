// The way of a word: its sentence is asked for, then it is written down with the mark of that sentence.

/** @import { AskedWord, Picked, Refused, SaidWord, Word, WordSent } from '../answers.js' */

/** `again` where no answer came after it went out: it may be written down already, so it goes again as it was, or not at all. */
/** @typedef {Exclude<SaidWord, Refused> | Refused | { again: () => Promise<Went> }} Went */

/** A number that no other form has: the same form sent twice is written down once. */
const draw = () => Array.from(crypto.getRandomValues(new Uint8Array(16)), (byte) => byte.toString(16).padStart(2, '0')).join('')

/**
 * @param {(word: Word, files: Picked[]) => Promise<AskedWord>} ask the sentence of a word
 * @param {(sent: WordSent) => Promise<SaidWord>} send
 */
export function sending(ask, send) {
  /** @param {WordSent} sent @returns {Promise<Went>} */
  const write = async (sent) => (await send(sent).catch(() => null)) ?? { again: () => write(sent) }

  /** @param {Word} word @param {Picked[]} files @returns {Promise<Went>} */
  return async (word, files) => {
    const asked = await ask(word, files).catch(() => null)
    if (!asked) return { refused: 'No answer came. Nothing went out.' }
    if ('refused' in asked) return asked
    return write({ form: draw(), word, ...(files.length ? { files } : {}), mark: asked.ask.mark })
  }
}
