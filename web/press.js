// The buttons of what waits on the owner: all that one does, the second question, and what became of a press.

import { el, moment, onGitHub } from './dom.js'

/** @import { Item, Press, Ready, Shown, Stand } from './answers.js' */

/** What a press at this stand would do. @param {Stand | null | undefined} stand */
const next = (stand) => (stand?.is === 'ready' ? stand : stand?.is === 'failed' ? stand.next : null)

/** @param {Stand | null | undefined} one @param {Stand | null | undefined} other */
const same = (one, other) => JSON.stringify(one) === JSON.stringify(other)

/**
 * @param {(sent: Press) => Promise<Stand>} send
 * @param {() => Promise<void>} look reads the items anew
 * @param {() => void} draw draws the items again
 */
export function buttons(send, look, draw) {
  /** @type {Map<number, Item>} */
  let items = new Map()
  /** What stood before the owner when he last said that he has read it. @type {Map<number, Ready>} */
  const read = new Map()
  /** The items with a press on its way: none takes another, whatever the list says meanwhile. @type {Set<number>} */
  const sending = new Set()
  /**
   * The answer to the last press of each, null when there was none, and the stand that the list had by then.
   * @type {Map<number, { at: Stand | null | undefined, answer: Stand | null }>}
   */
  const pressed = new Map()
  /** @type {{ n: number, mark: string } | undefined} */
  let asking
  const question = el('dialog', 'ask again')
  question.ariaLabel = 'Second question'
  question.addEventListener('close', () => {
    asking = undefined
    question.replaceChildren()
  })
  // A key held down repeats, and each repeat would press whatever stands here by then.
  question.addEventListener('keydown', once)
  document.body.append(question)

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
    const answer = await send({ send: 'press', item: n, mark, again }).catch(() => null)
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
    if (now.shown.again === null) return void go(n, now.mark, false)
    ask(n, now, now.shown.again, button)
  }

  /**
   * The second question opens on the side of the button that has more room and never over it, so that a double press
   * doesn't answer it.
   * @param {number} n
   * @param {Ready} ready
   * @param {string} words
   * @param {HTMLElement} button
   */
  function ask(n, { mark, shown }, words, button) {
    const no = el('button', 'button', 'No')
    const yes = el('button', 'button advise', `Yes: ${shown.words}`)
    no.type = yes.type = 'button'
    no.autofocus = true
    no.addEventListener('click', () => question.close())
    yes.addEventListener('click', () => {
      question.close()
      void go(n, mark, true)
    })
    question.replaceChildren(el('h2', '', words), el('div', 'buttons', no, yes))
    const { top, bottom } = button.getBoundingClientRect()
    const below = innerHeight - bottom
    question.classList.toggle('below', below > top)
    question.style.setProperty('--room', `${Math.max(top, below)}px`)
    asking = { n, mark }
    question.showModal()
  }

  /** @param {Item} item @param {Ready} ready */
  function ready({ n, stand }, { shown, mark }) {
    const last = pressed.get(n)
    const unanswered = last?.answer === null && same(stand, last.at)
    const before = read.get(n)
    const changed = before && before.mark !== mark ? differences(before.shown, shown) : undefined
    const facts = shown.facts.flatMap(({ name, text }) => [
      el('dt', changed?.has(name) ? 'changed' : '', name),
      el('dd', '', text),
    ])
    const button = el('button', 'button advise press', changed ? 'I have read what changed' : shown.words)
    button.type = 'button'
    button.dataset.mark = mark
    // The second of two quick presses would fall on whatever stands here by then.
    button.addEventListener('click', ({ detail }) => detail < 2 && press(n, button))
    button.addEventListener('keydown', once)
    return [
      el('h4', '', 'What the button does'),
      el('dl', '', ...facts),
      ...(shown.notes.length ? [el('h4', '', 'Read before you press'), lines(shown.notes)] : []),
      ...(changed ? [el('p', 'changed', `This changed while it was open${changed.size ? `: ${[...changed].join(', ')}` : ''}.`)] : []),
      ...(unanswered && !sending.has(n)
        ? [el('p', 'changed', 'The press had no answer. By the list it did not start.')]
        : []),
      sending.has(n) ? el('p', 'quiet', 'Sent. Waiting for the answer…') : el('div', 'buttons', button),
    ]
  }

  /** @param {Item} item @param {Stand} stand */
  function drawn(item, stand) {
    switch (stand.is) {
      case 'ready':
        return ready(item, stand)
      case 'stopped':
        return [el('h4', '', 'It can’t be pressed now'), lines(stand.why)]
      case 'pressed':
        return [el('h4', '', `Pressed, ${moment(stand.at)}`), el('p', '', 'It runs.'), ...link(stand.link)]
      case 'listed':
        return [el('h4', '', 'Pressed with others'), el('p', '', 'It waits for its turn.')]
      case 'done':
        return [el('h4', '', `Done, ${moment(stand.at)}`), ...onGitHub(stand.link)]
      case 'failed':
        return [
          el('h4', '', `Failed, ${moment(stand.at)}`),
          el('p', '', stand.why),
          ...link(stand.link),
          ...(stand.next ? ready(item, stand.next) : []),
        ]
      case 'unanswered':
        return [
          el('h4', '', `Pressed, ${moment(stand.at)}, and nothing says what became of it`),
          ...onGitHub(stand.link, 'Look on GitHub'),
        ]
    }
  }

  return {
    /** @param {Item[]} all */
    update(all) {
      items = new Map(all.map((item) => [item.n, item]))
      for (const kept of [read, pressed]) for (const n of kept.keys()) if (!items.has(n)) kept.delete(n)
      if (!asking) return
      if (next(standOf(asking.n))?.mark !== asking.mark) question.close()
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
      return [el('section', 'act', ...drawn(item, stand)), ...(item.link ? onGitHub(item.link) : [])]
    },
  }
}

/** Takes the first press of a key and none of its repeats. @param {KeyboardEvent} event */
function once(event) {
  if (event.repeat) event.preventDefault()
}

/** What shows an act on GitHub. @param {string | null} address */
const link = (address) => (address ? onGitHub(address) : [])

/** @param {string[]} texts */
const lines = (texts) => el('ul', '', ...texts.map((text) => el('li', '', text)))

/**
 * The names of the parts that differ, what is to be read before a press among them.
 * @param {Shown} before
 * @param {Shown} now
 */
function differences(before, now) {
  /** @param {Shown} shown */
  const parts = ({ words, facts, notes, again }) => [
    ['the button', words],
    ...facts.map(({ name, text }) => [name, text]),
    ...notes.map((note) => ['what to read first', note]),
    ['the second question', again ?? ''],
  ]
  /** @param {string[][]} some @param {string[][]} others */
  const missing = (some, others) =>
    some.filter(([name, text]) => !others.some((other) => other[0] === name && other[1] === text))
  const [was, is] = [parts(before), parts(now)]
  return new Set([...missing(is, was), ...missing(was, is)].map(([name]) => name))
}
