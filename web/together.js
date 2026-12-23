// Several buttons pressed at once: which ones, the question that names all, and how far each list came.

import { el, moment, once } from './dom.js'
import { next, parts, said, same } from './stands.js'

/** @import { Item, PressedList, Ready, ReadyList, Sent, Stand, Waits } from './answers.js' */
/** @import { question } from './question.js' */

/** The most that one list takes. */
const MOST = 32

/**
 * @param {HTMLElement} place
 * @param {(items: number[]) => Promise<ReadyList>} read the question for these, in this order
 * @param {(sent: Exclude<Sent, { send: 'press' | 'ask' | 'word' }>) => Promise<PressedList>} send
 * @param {() => Promise<void>} look reads the items anew
 * @param {() => void} redraw draws the items and this again
 * @param {ReturnType<typeof question>} second
 * @param {Set<number>} sending the items with a press on its way
 * @param {(n: number) => Stand | null | undefined} standOf where an item stands, a press of it alone included
 */
export function together(place, read, send, look, redraw, second, sending, standOf) {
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

  const markOf = (/** @type {number} */ n) => next(standOf(n))?.mark
  const what = (/** @type {number} */ n) => items.find((item) => item.n === n)?.what ?? `Number ${n}`

  /** Chooses no longer what has changed; what a press on its way does to its items is told by its answer. */
  function drop() {
    const gone = [...chosen].filter(([n, mark]) => markOf(n) !== mark && !sending.has(n)).map(([n]) => n)
    for (const n of gone) chosen.delete(n)
    return gone
  }

  /** Sends one press and shows its answer until the items have one of their own. @param {Exclude<Sent, { send: 'press' | 'ask' | 'word' }>} sent */
  async function go(sent) {
    const held = sent.send === 'press_list' ? sent.items : sent.send === 'go_on' ? [sent.press.item] : []
    if (busy || held.some((n) => sending.has(n))) return
    busy = true
    note = ''
    for (const n of held) sending.add(n)
    const before = lists
    redraw()
    const answer = await send(sent).catch(() => null)
    if (answer) {
      const of = (/** @type {PressedList[]} */ all) => all.find(({ list }) => list === answer.list)
      const at = of(lists)
      // Items that know of the press say more than its answer.
      if (same(at, of(before))) answered.set(answer.list, { at, answer })
      else answered.delete(answer.list)
      redraw()
    }
    // What has started, without an answer too, the items say: until then none of them is pressed again.
    await look()
    for (const n of held) sending.delete(n)
    busy = false
    if (answer && sent.send === 'press_list') chosen.clear()
    drop()
    note = answer ? '' : 'The press had no answer. What started stands here.'
    redraw()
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
    // It was off while the question was read; from here the browser finds back to it once the question closes.
    document.getElementById('press-chosen')?.focus({ preventScroll: true })
    const holds = () => order.every((n) => marks.get(n) === markOf(n) && !sending.has(n))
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
    made.addEventListener('keydown', once)
    return made
  }

  function choice() {
    const open = items.filter(({ n }) => next(standOf(n)))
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
    press.disabled ||= !many || many > MOST || [...chosen.keys()].some((n) => sending.has(n))
    return [
      el('h2', '', 'Press several at once'),
      box('choose-all', 'All of them', open.every(({ n }) => chosen.has(n)), (on) => open.forEach((item) => choose(item, on))),
      ...open.map((item) => {
        const words = /** @type {Ready} */ (next(standOf(item.n))).shown.words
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
    // The id says what a button presses: the focus never passes to one for something else.
    const on = () =>
      now &&
      button(
        `go-on-${list}-${item}-${now.mark}`,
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
      button(`skip-${list}-${item}`, 'Leave it, run the rest', () => void go({ send: 'skip', list, item })),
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
      // Without an answer nothing tells what has changed: the marks say it once there is one.
      const gone = waits ? drop() : []
      if (gone.length) note = `${gone.map(what).join(', ')}: changed, and no longer chosen.`
      draw()
    },
  }
}
