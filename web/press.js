// The buttons of what waits on the owner: all that one does, and what became of a press.

import { el, onGitHub, once, short, stands, takes } from './dom.js'
import { facts, next, notes, parts, refusal, said, same } from './stands.js'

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
  /** What stood before the owner when he opened it, by the place he reads it at. @type {Map<string, Read>} */
  const read = new Map()
  /**
   * The answer to the last press of each, null when none told a stand, why it was refused, and the stand that the list
   * had by then.
   * @type {Map<number, { at: Stand | null | undefined, answer: Stand | null, refused: string }>}
   */
  const pressed = new Map()
  /** The mark that each button has. @type {import('./dom.js').Shows} */
  const marks = new Map()

  /** The answer to a press stands until the list has one of its own. @param {number} n */
  function standOf(n) {
    const now = items.get(n)?.stand
    const press = pressed.get(n)
    return press?.answer && same(now, press.at) ? press.answer : now
  }

  /** Gets ready for a press of the button that the owner has before him. @param {number} n */
  function opened(n) {
    const now = next(standOf(n))
    if (now?.shown.passkey) sends.expect({ item: n, mark: now.mark })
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

  /** @param {Item} item @param {Ready} ready @param {'list' | 'card'} where @param {HTMLElement[]} beside what stands beside the button */
  function ready({ n, stand, unread }, { shown, mark }, where, beside) {
    const last = pressed.get(n)
    const unanswered = last?.answer === null && same(stand, last.at)
    const before = read.get(`${where} ${n}`)
    const changed = before && changes(before, { shown, mark, unread })
    stands(marks, n, mark)
    const button = el('button', 'button advise press', shown.words)
    button.type = 'button'
    button.dataset.mark = mark
    // The second of two quick presses would fall on whatever stands here by then.
    button.addEventListener('click', ({ detail }) => detail < 2 && takes(marks, n) && void go(n, { shown, mark }))
    button.addEventListener('keydown', once)
    return [
      ...(where === 'list' ? [el('h4', '', 'What the button does'), ...parts(shown, changed)] : notes(shown)),
      ...(changed ? [el('p', 'changed', `This changed while it was open${changed.size ? `: ${[...changed].join(', ')}` : ''}.`)] : []),
      ...(unanswered && !sending.has(n)
        ? [el('p', 'changed', last.refused ? refusal(last.refused, (n) => items.get(n)?.what ?? 'this') : 'The press had no answer. The list does not show it yet. It may still start.')]
        : []),
      sending.has(n) ? el('p', 'quiet', 'Sent. Waiting for the answer…') : el('div', 'buttons', button, ...beside),
    ]
  }

  return {
    stand: standOf,
    opened,
    /** All that a press does now; nothing where there is none. @param {number} n */
    facts(n) {
      const now = next(standOf(n))
      return now ? [el('section', 'act', el('h4', '', 'What the button does'), facts(now.shown))] : []
    },
    /** @param {Item[]} all */
    update(all) {
      items = new Map(all.map((item) => [item.n, item]))
      for (const kept of [pressed, marks]) for (const n of kept.keys()) if (!items.has(n)) kept.delete(n)
      for (const place of read.keys()) if (!items.has(Number(place.split(' ')[1]))) read.delete(place)
    },
    /**
     * What stands at an item instead of the way to GitHub; none for one without an act.
     * @param {number} n
     * @param {boolean} open whether the owner has it before him
     * @param {'list' | 'card'} [where] on the card its facts stand apart from the button
     */
    of(n, open, where = 'list') {
      const item = items.get(n)
      const stand = standOf(n)
      if (!item || !stand) return undefined
      const now = next(stand)
      const place = `${where} ${n}`
      if (now) {
        const before = open ? read.get(place) : undefined
        const drawn = { ...now, unread: item.unread }
        // What GitHub tells first is the whole of what he began to read.
        if (!before || (before.unread && !item.unread && !changes(before, drawn))) read.set(place, drawn)
      }
      const card = where === 'card'
      // On the card the button stands before him from the first draw.
      if (open || card) opened(n)
      const way = item.link ? onGitHub(item.link, card ? short(item.link) : undefined) : []
      const beside = card && now && !sending.has(n) ? way : []
      const drawn = [...(stand.is === 'ready' ? [] : said(stand)), ...(now ? ready(item, now, where, beside) : [])]
      return [el('section', 'act', ...drawn), ...(beside.length ? [] : way)]
    },
  }
}

/** Whether nothing is left to do for the owner. @param {Stand | null | undefined} stand */
export const settled = (stand) => !!stand && ['listed', 'pressed', 'done'].includes(stand.is)

/** What the owner read of a button, and whether GitHub had yet to tell of it. @typedef {Ready & { unread?: boolean }} Read */

/**
 * The names of the parts that changed, an empty set where only a press failed since; nothing where all is as it was.
 * @param {Read} before
 * @param {Read} now
 */
function changes(before, now) {
  const differ = differences(before.shown, now.shown)
  // Without GitHub's word a button lacks parts and has a note that says so: only a part that both have can change.
  if (before.unread || now.unread) {
    const both = [before, now].map(({ shown }) => new Set(['the button', ...shown.facts.map(({ name }) => name)]))
    for (const name of differ) if (!both.every((names) => names.has(name))) differ.delete(name)
  }
  // A finding or a red check changes what he reads, and no mark.
  return differ.size || before.mark !== now.mark ? differ : undefined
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
