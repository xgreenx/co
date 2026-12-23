// The buttons of what waits on the owner: all that one does, the second question, and what became of a press.

import { el, onGitHub, once } from './dom.js'
import { next, parts, said, same } from './stands.js'

/** @import { Item, Press, Ready, Shown, Stand } from './answers.js' */
/** @import { question } from './question.js' */

/**
 * @param {(sent: Press) => Promise<Stand>} send
 * @param {() => Promise<void>} look reads the items anew
 * @param {() => void} draw draws the items again
 * @param {ReturnType<typeof question>} second
 * @param {Set<number>} sending the items with a press on its way: none takes another, whatever the list says meanwhile
 */
export function buttons(send, look, draw, second, sending) {
  /** @type {Map<number, Item>} */
  let items = new Map()
  /** What stood before the owner when he last said that he has read it. @type {Map<number, Ready>} */
  const read = new Map()
  /**
   * The answer to the last press of each, null when there was none, and the stand that the list had by then.
   * @type {Map<number, { at: Stand | null | undefined, answer: Stand | null }>}
   */
  const pressed = new Map()

  /** The answer to a press stands until the list has one of its own. @param {number} n */
  function standOf(n) {
    const now = items.get(n)?.stand
    const press = pressed.get(n)
    return press?.answer && same(now, press.at) ? press.answer : now
  }

  /** @param {number} n @param {string} mark @param {boolean} again */
  async function go(n, mark, again) {
    if (sending.has(n)) return
    sending.add(n)
    const before = items.get(n)?.stand
    draw()
    const answer = await send({ item: n, mark, again }).catch(() => null)
    // It may have started all the same, which the list says.
    if (!answer) await look()
    sending.delete(n)
    const at = items.get(n)?.stand
    // A list that knows of the press says more than its answer.
    if (at?.is === 'ready' || same(at, before)) pressed.set(n, { at, answer })
    else pressed.delete(n)
    draw()
  }

  /** @param {number} n @param {HTMLElement} button */
  function press(n, button) {
    const now = next(standOf(n))
    if (!now) return
    if (read.get(n)?.mark !== now.mark) {
      read.set(n, now)
      return draw()
    }
    const { shown, mark } = now
    if (shown.again === null) return void go(n, mark, false)
    const holds = () => next(standOf(n))?.mark === mark
    second.ask({ words: shown.again, yes: `Yes: ${shown.words}`, beside: button, holds }, () => void go(n, mark, true))
  }

  /** @param {Item} item @param {Ready} ready */
  function ready({ n, stand }, { shown, mark }) {
    const last = pressed.get(n)
    const unanswered = last?.answer === null && same(stand, last.at)
    const before = read.get(n)
    const changed = before && before.mark !== mark ? differences(before.shown, shown) : undefined
    const button = el('button', 'button advise press', changed ? 'I have read what changed' : shown.words)
    button.type = 'button'
    button.dataset.mark = mark
    // The second of two quick presses would fall on whatever stands here by then.
    button.addEventListener('click', ({ detail }) => detail < 2 && press(n, button))
    button.addEventListener('keydown', once)
    return [
      el('h4', '', 'What the button does'),
      ...parts(shown, changed),
      ...(changed ? [el('p', 'changed', `This changed while it was open${changed.size ? `: ${[...changed].join(', ')}` : ''}.`)] : []),
      ...(unanswered && !sending.has(n)
        ? [el('p', 'changed', 'The press had no answer. By the list it did not start.')]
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
  const texts = ({ words, facts, notes, again }) => [
    ['the button', words],
    ...facts.map(({ name, text }) => [name, text]),
    ...notes.map((note) => ['what to read first', note]),
    ['the second question', again ?? ''],
  ]
  /** @param {string[][]} some @param {string[][]} others */
  const missing = (some, others) =>
    some.filter(([name, text]) => !others.some((other) => other[0] === name && other[1] === text))
  const [was, is] = [texts(before), texts(now)]
  return new Set([...missing(is, was), ...missing(was, is)].map(([name]) => name))
}
