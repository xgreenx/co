// Several buttons pressed at once: which ones, the question that names all, and how far each list came.

import { el, moment } from './dom.js'
import { next, parts, said, same } from './stands.js'

/** @import { Item, PressedList, Ready, ReadyList, Sent, Waits } from './answers.js' */
/** @import { question } from './question.js' */

/** The most that one list takes. */
const MOST = 32

/**
 * @param {HTMLElement} place
 * @param {(items: number[]) => Promise<ReadyList>} read the question for these, in this order
 * @param {(sent: Exclude<Sent, { send: 'press' | 'ask' | 'word' }>) => Promise<PressedList>} send
 * @param {() => Promise<void>} look reads the items anew
 * @param {ReturnType<typeof question>} second
 */
export function together(place, read, send, look, second) {
  /** @type {Item[]} */
  let items = []
  /** @type {PressedList[]} */
  let lists = []
  /** The chosen ones, each with the mark it had then. @type {Map<number, string>} */
  const chosen = new Map()
  /** The answer to a press on a list, at what the items said of it then. @type {Map<number, { at: PressedList | undefined, answer: PressedList }>} */
  const answered = new Map()
  let busy = false
  let note = ''

  const markOf = (/** @type {number} */ n) => next(items.find((item) => item.n === n)?.stand)?.mark
  const what = (/** @type {number} */ n) => items.find((item) => item.n === n)?.what ?? `Number ${n}`

  /** Sends one press and shows its answer until the items have one of their own. @param {Exclude<Sent, { send: 'press' | 'ask' | 'word' }>} sent */
  async function go(sent) {
    busy = true
    note = ''
    draw()
    const answer = await send(sent).catch(() => null)
    if (answer) answered.set(answer.list, { at: lists.find(({ list }) => list === answer.list), answer })
    // It may have started all the same, which the items say.
    else await look()
    busy = false
    if (answer && sent.send === 'press_list') {
      chosen.clear()
      // A read before the answer may have found the pressed ones changed.
      note = ''
    }
    if (!answer) note = 'The press had no answer. What started stands here.'
    draw()
  }

  async function ask() {
    const order = items.map(({ n }) => n).filter((n) => chosen.has(n))
    const marks = new Map(chosen)
    busy = true
    note = ''
    draw()
    const list = await read(order).catch(() => null)
    busy = false
    if (!list) note = 'The question for these has no answer now.'
    draw()
    const holds = () => order.every((n) => marks.get(n) === markOf(n))
    if (!list || !holds()) return
    const all = list.shown.items.map(({ item, shown }) =>
      el(
        'li',
        '',
        el('strong', '', what(item)),
        ...parts(shown),
        ...(shown.again ? [el('p', 'changed', shown.again)] : []),
      ),
    )
    const yes = all.length === 1 ? 'Yes: run it' : `Yes: run all ${all.length}`
    second.ask({ words: list.shown.again, yes, body: [el('ol', '', ...all)], holds }, () =>
      void go({ send: 'press_list', items: order, mark: list.mark }),
    )
  }

  /** @param {string} id @param {string} words @param {(button: HTMLElement) => void} press @param {boolean} [advise] */
  function button(id, words, press, advise = false) {
    const made = el('button', advise ? 'button advise' : 'button', words)
    made.type = 'button'
    made.id = id
    made.disabled = busy
    made.addEventListener('click', ({ detail }) => detail < 2 && press(made))
    return made
  }

  function choice() {
    const open = items.filter(({ stand }) => next(stand))
    if (open.length < 2) return []
    /** @param {string} id @param {string} words @param {boolean} on @param {(on: boolean) => void} set */
    const box = (id, words, on, set) => {
      const input = el('input', '')
      input.type = 'checkbox'
      input.id = id
      input.toggleAttribute('checked', on)
      input.disabled = busy
      input.addEventListener('change', () => {
        set(input.checked)
        note = ''
        draw()
      })
      return el('label', '', input, ` ${words}`)
    }
    /** @param {Item} item @param {boolean} on */
    const choose = ({ n }, on) => (on ? chosen.set(n, /** @type {string} */ (markOf(n))) : chosen.delete(n))
    const many = chosen.size
    const press = button('press-chosen', many ? `Read ${many} and press once` : 'Choose some first', () => void ask(), true)
    press.disabled ||= !many || many > MOST
    return [
      el('h2', '', 'Press several at once'),
      box('choose-all', 'All of them', open.every(({ n }) => chosen.has(n)), (on) => open.forEach((item) => choose(item, on))),
      ...open.map((item) => {
        const words = /** @type {Ready} */ (next(item.stand)).shown.words
        return box(`choose-${item.n}`, `${item.what} (${words})`, chosen.has(item.n), (on) => choose(item, on))
      }),
      ...(many > MOST ? [el('p', 'quiet', `At most ${MOST} run in one list.`)] : []),
      el('div', 'buttons', press),
    ]
  }

  /** @param {PressedList} pressed */
  function drawn({ list, at, stand, items: all }) {
    const done = all.filter((item) => item.stand.is === 'done').length
    const stopped = stand.is === 'stopped' ? all.find(({ item }) => item === stand.item) : undefined
    const goes = { runs: 'runs', stopped: 'stopped', ended: 'has ended' }[stand.is]
    const rows = all.map((one) => {
      const now = next(one.stand)
      const here = one === stopped
      return el(
        'li',
        here ? 'here' : '',
        el('strong', '', what(one.item)),
        el('span', 'quiet', ` ${one.words}`),
        ...(one.stand.is === 'ready' ? [el('h4', '', 'It has changed since you read it')] : said(one.stand)),
        ...(here && now ? [el('h4', '', 'What going on does'), ...parts(now.shown)] : []),
        ...(here ? [ways(list, one.item, now)] : []),
      )
    })
    return el(
      'section',
      'act list',
      el('h2', '', `Pressed together, ${moment(at)}: ${done} of ${all.length} done, it ${goes}`),
      el('ol', '', ...rows),
      ...(stand.is === 'runs' ? [el('div', 'buttons', button(`end-${list}`, 'Start no more of it', () => void go({ send: 'end', list })))] : []),
    )
  }

  /** How a stopped list goes on. @param {number} list @param {number} item @param {Ready | null} now */
  function ways(list, item, now) {
    const on = () =>
      now &&
      button(
        `go-on-${list}`,
        'Go on with it',
        (beside) => {
          const { shown, mark } = now
          const press = (/** @type {boolean} */ again) => void go({ send: 'go_on', list, press: { item, mark, again } })
          if (shown.again === null) return press(false)
          const holds = () => next(standing().find((one) => one.list === list)?.items.find((one) => one.item === item)?.stand)?.mark === mark
          second.ask({ words: shown.again, yes: `Yes: ${shown.words}`, beside, holds }, () => press(true))
        },
        true,
      )
    const made = el(
      'div',
      'buttons',
      ...[on()].filter((made) => made !== null),
      button(`skip-${list}`, 'Leave it, run the rest', () => void go({ send: 'skip', list, item })),
      button(`end-${list}`, 'End the list', () => void go({ send: 'end', list })),
    )
    // What the buttons send tells them apart where their words are the same.
    made.dataset.item = `${item}`
    if (now) made.dataset.mark = now.mark
    return made
  }

  /** The lists as they stand: by the items, or by a press that they don't know yet. */
  function standing() {
    const known = lists.map((one) => {
      const last = answered.get(one.list)
      return last && same(last.at, one) ? last.answer : one
    })
    const fresh = [...answered.values()].filter(({ at, answer }) => !at && !lists.some(({ list }) => list === answer.list))
    return [...known, ...fresh.map(({ answer }) => answer)]
  }

  function draw() {
    const fresh = el('div', place.className, ...standing().map(drawn), ...choice(), ...(note ? [el('p', 'changed', note)] : []))
    if (fresh.isEqualNode(place)) return
    const focused = place.contains(document.activeElement) ? document.activeElement?.id : undefined
    place.replaceChildren(...fresh.childNodes)
    if (focused) document.getElementById(focused)?.focus({ preventScroll: true })
  }

  return {
    /** @param {Waits | null | undefined} waits */
    update(waits) {
      const before = lists
      items = waits?.items ?? []
      lists = waits?.lists ?? []
      // An answer that the items have caught up with, or a list that is gone, has nothing more to say.
      for (const [list, { at }] of answered) {
        const now = lists.find((one) => one.list === list)
        if (now ? !same(now, at) : before.some((one) => one.list === list) || !waits) answered.delete(list)
      }
      const gone = [...chosen].filter(([n, mark]) => markOf(n) !== mark).map(([n]) => n)
      for (const n of gone) chosen.delete(n)
      if (gone.length && waits) note = `${gone.map(what).join(', ')}: changed, and no longer chosen.`
      draw()
    },
  }
}
