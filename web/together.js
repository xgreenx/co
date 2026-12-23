// Several buttons pressed at once: which ones, what each does, and how far each list came.

import { el, moment, once } from './dom.js'
import { agreed, next, parts, said, same } from './stands.js'

/** @import { Item, PressedList, Ready, ReadyList, Sent, Stand, Waits } from './answers.js' */

/** The most that one list takes. */
const MOST = 32

/**
 * @param {HTMLElement} place
 * @param {(items: number[]) => Promise<ReadyList>} read what a press on these would do, in this order
 * @param {(sent: Exclude<Sent, { send: 'press' }>) => Promise<PressedList>} send
 * @param {() => Promise<void>} look reads the items anew
 * @param {() => void} redraw draws the items and this again
 * @param {Set<number>} sending the items with a press on its way
 * @param {(n: number) => Stand | null | undefined} standOf where an item stands, a press of it alone included
 */
export function together(place, read, send, look, redraw, sending, standOf) {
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

  /** Sends one press and shows its answer until the items have one of their own. @param {Exclude<Sent, { send: 'press' }>} sent */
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

  /** Presses the chosen ones, if each is still what stands here in full. */
  async function pressAll() {
    const order = items.map(({ n }) => n).filter((n) => chosen.has(n))
    const shown = order.map((n) => ({ item: n, shown: next(standOf(n))?.shown }))
    busy = true
    note = ''
    draw()
    const list = await read(order).catch(() => null)
    busy = false
    if (list && same(list.shown.items, shown)) return go({ send: 'press_list', items: order, mark: list.mark })
    note = list ? 'Nothing was pressed: what these do has changed. Read them once more.' : 'Nothing was pressed: there was no answer.'
    draw()
    if (list) await look()
  }

  /** @param {string} id @param {string} words @param {() => void} press @param {boolean} [advise] */
  function button(id, words, press, advise = false) {
    const made = el('button', advise ? 'button advise' : 'button', words)
    made.type = 'button'
    made.id = id
    made.disabled = busy
    made.addEventListener('click', ({ detail }) => detail < 2 && press())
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
    const press = button('press-chosen', many ? (many === 1 ? 'Run it' : `Run all ${many}`) : 'Choose some first', () => void pressAll(), true)
    press.disabled ||= !many || many > MOST || [...chosen.keys()].some((n) => sending.has(n))
    return [
      el('h2', '', 'Press several at once'),
      box('choose-all', 'All of them', open.every(({ n }) => chosen.has(n)), (on) => open.forEach((item) => choose(item, on))),
      ...open.map((item) => {
        const { shown } = /** @type {Ready} */ (next(standOf(item.n)))
        const one = box(`choose-${item.n}`, `${item.what} (${shown.words})`, chosen.has(item.n), (on) => choose(item, on))
        return chosen.has(item.n) ? el('div', 'chosen', one, ...parts(shown)) : one
      }),
      ...(many > 1 ? [el('p', 'quiet', 'They run one after the other, in this order; the first that fails stops the rest.')] : []),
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
        () => {
          const { shown, mark } = now
          void go({ send: 'go_on', list, press: { item, mark, ...agreed(shown) } })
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
