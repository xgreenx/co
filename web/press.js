// The buttons of what waits on the owner: all that one does, and what became of a press.

import { el, onGitHub, once } from './dom.js'
import { next, parts, refusal, said, same } from './stands.js'

/** @import { Item, Press, Ready, Refused, Shown, Stand } from './answers.js' */

/**
 * @param {{ press: (sent: Press, passkey: boolean) => Promise<Stand | Refused>, expect: (sent: Press) => void }} sends presses,
 * and gets ready for a press that takes the passkey over the internet
 * @param {() => Promise<void>} look reads the items anew
 * @param {() => void} draw draws the items again
 * @param {Set<number>} sending the items with a press on its way: none takes another, whatever the list says meanwhile
 */
export function buttons(sends, look, draw, sending) {
  /** @type {Map<number, Item>} */
  let items = new Map()
  /** What stood before the owner when he opened it. @type {Map<number, Ready>} */
  const read = new Map()
  /**
   * The answer to the last press of each, null when none told a stand, why it was refused, and the stand that the list
   * had by then.
   * @type {Map<number, { at: Stand | null | undefined, answer: Stand | null, refused: string }>}
   */
  const pressed = new Map()

  /** The answer to a press stands until the list has one of its own. @param {number} n */
  function standOf(n) {
    const now = items.get(n)?.stand
    const press = pressed.get(n)
    return press?.answer && same(now, press.at) ? press.answer : now
  }

  /** @param {number} n @param {Ready} ready */
  async function go(n, { shown, mark }) {
    if (sending.has(n)) return
    sending.add(n)
    const before = items.get(n)?.stand
    draw()
    const told = await sends.press({ item: n, mark }, shown.passkey).catch(() => null)
    const refused = told && 'refused' in told ? told.refused : ''
    const answer = told && 'is' in told ? told : null
    // It may have started all the same, which the list says.
    if (!answer) await look()
    sending.delete(n)
    const at = items.get(n)?.stand
    // A list that knows of the press says more than its answer.
    if (at?.is === 'ready' || same(at, before)) pressed.set(n, { at, answer, refused })
    else pressed.delete(n)
    draw()
  }

  /** @param {Item} item @param {Ready} ready */
  function ready({ n, stand }, { shown, mark }) {
    const last = pressed.get(n)
    const unanswered = last?.answer === null && same(stand, last.at)
    const before = read.get(n)
    const changed = before && before.mark !== mark ? differences(before.shown, shown) : undefined
    const button = el('button', 'button advise press', shown.words)
    button.type = 'button'
    button.dataset.mark = mark
    // The second of two quick presses would fall on whatever stands here by then.
    button.addEventListener('click', ({ detail }) => detail < 2 && void go(n, { shown, mark }))
    button.addEventListener('keydown', once)
    return [
      el('h4', '', 'What the button does'),
      ...parts(shown, changed),
      ...(changed ? [el('p', 'changed', `This changed while it was open${changed.size ? `: ${[...changed].join(', ')}` : ''}.`)] : []),
      ...(unanswered && !sending.has(n)
        ? [el('p', 'changed', last.refused ? refusal(last.refused, (n) => items.get(n)?.what ?? 'this') : 'The press had no answer. By the list it did not start.')]
        : []),
      sending.has(n) ? el('p', 'quiet', 'Sent. Waiting for the answer…') : el('div', 'buttons', button),
    ]
  }

  return {
    stand: standOf,
    /** @param {Item[]} all */
    update(all) {
      items = new Map(all.map((item) => [item.n, item]))
      for (const kept of [read, pressed]) for (const n of kept.keys()) if (!items.has(n)) kept.delete(n)
    },
    /**
     * What stands at an item instead of the way to GitHub; none for one without an act.
     * @param {number} n
     * @param {boolean} open whether the owner has it before him
     */
    of(n, open) {
      const item = items.get(n)
      const stand = standOf(n)
      if (!item || !stand) return undefined
      const now = next(stand)
      if (now && !(open && read.has(n))) read.set(n, now)
      if (now?.shown.passkey && open) sends.expect({ item: n, mark: now.mark })
      const drawn = [...(stand.is === 'ready' ? [] : said(stand)), ...(now ? ready(item, now) : [])]
      return [el('section', 'act', ...drawn), ...(item.link ? onGitHub(item.link) : [])]
    },
  }
}

/**
 * The names of the parts that differ, what is to be read before a press among them.
 * @param {Shown} before
 * @param {Shown} now
 */
function differences(before, now) {
  /** @param {Shown} shown */
  const texts = ({ words, facts, notes }) => [
    ['the button', words],
    ...facts.map(({ name, text }) => [name, text]),
    ...notes.map((note) => ['a note', note]),
  ]
  /** @param {string[][]} some @param {string[][]} others */
  const missing = (some, others) =>
    some.filter(([name, text]) => !others.some((other) => other[0] === name && other[1] === text))
  const [was, is] = [texts(before), texts(now)]
  return new Set([...missing(is, was), ...missing(was, is)].map(([name]) => name))
}
