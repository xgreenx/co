// Several buttons pressed at once: which ones, what each does, and how far each list came.

import { el, moment, once, stands, takes } from './dom.js'
import { next, parts, refusal, said, same } from './stands.js'

/** @import { Item, Press, PressedList, Ready, Refused, Sent, Stand, Waits } from './answers.js' */

/** The most that one list takes. */
const MOST = 32

/**
 * @param {HTMLElement} place
 * @param {{ press: (sent: Exclude<Sent, { send: 'press' | 'ask' | 'word' }>, passkey: boolean) => Promise<PressedList | Refused>, expect: (sent: Sent) => void }} sends
 * presses, and gets ready for a press that takes the passkey over the internet
 * @param {() => Promise<void>} look reads the items anew
 * @param {() => void} redraw draws the items and this again
 * @param {Set<number>} sending the items with a press on its way
 * @param {(n: number) => Stand | null | undefined} standOf where an item stands, a press of it alone included
 */
export function together(place, sends, look, redraw, sending, standOf) {
  /** @type {Item[]} */
  let items = []
  /** @type {PressedList[]} */
  let lists = []
  /** The chosen ones, each with the mark it had then. @type {Map<number, string>} */
  const chosen = new Map()
  /** The answer to a press on a list, at what the items said of it then. @type {Map<number, { at: PressedList | undefined, answer: PressedList }>} */
  const answered = new Map()
  /** What each list waits for. @type {import('./dom.js').Shows} */
  const waits = new Map()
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

  /** Sends one press and shows its answer until the items have one of their own. @param {Exclude<Sent, { send: 'press' | 'ask' | 'word' }>} sent @param {boolean} [passkey] */
  async function go(sent, passkey = false) {
    const held = sent.send === 'press_list' ? sent.items.map(({ item }) => item) : sent.send === 'go_on' ? [sent.press.item] : []
    if (busy || held.some((n) => sending.has(n))) return
    busy = true
    note = ''
    for (const n of held) sending.add(n)
    const before = lists
    redraw()
    const told = await sends.press(sent, passkey).catch(() => null)
    const refused = told && 'refused' in told ? told.refused : ''
    const answer = told && 'list' in told ? told : null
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
    note = refused ? refusal(refused, what) : answer ? '' : 'The press had no answer. What started stands here.'
    redraw()
  }

  /** The press on the chosen ones, each at the mark of what stands here in full. @returns {{ send: 'press_list', items: Press[] }} */
  function all() {
    const each = items.flatMap(({ n }) => {
      const mark = chosen.get(n)
      return mark ? [{ item: n, mark }] : []
    })
    return { send: 'press_list', items: each }
  }

  const takesPasskey = () => [...chosen.keys()].some((n) => next(standOf(n))?.shown.passkey)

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
    const press = button('press-chosen', many ? (many === 1 ? 'Run it' : `Run all ${many}`) : 'Choose some first', () => void go(all(), takesPasskey()), true)
    if (many && takesPasskey() && !busy) sends.expect(all())
    press.disabled ||= !many || many > MOST || [...chosen.keys()].some((n) => sending.has(n))
    return [
      el('h2', '', 'Press several at once'),
      box('choose-all', 'All of them', open.every(({ n }) => chosen.has(n)), (on) => open.forEach((item) => choose(item, on))),
      ...open.map((item) => {
        const { shown } = /** @type {Ready} */ (next(standOf(item.n)))
        const one = box(`choose-${item.n}`, `${item.what} (${shown.words})`, chosen.has(item.n), (on) => choose(item, on))
        return chosen.has(item.n) ? el('div', 'chosen', one, ...(shown.failed ? [el('p', 'changed', `Its last press failed, ${moment(shown.failed)}.`)] : []), ...parts(shown)) : one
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
    stands(waits, list, stopped ? `${stopped.item} ${next(stopped.stand)?.mark ?? ''}` : '')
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
    /** @type {Extract<Sent, { send: 'go_on' }> | null} */
    const sent = now && { send: 'go_on', list, press: { item, mark: now.mark } }
    if (sent && now?.shown.passkey && !busy) sends.expect(sent)
    // The id says what a button presses: the focus never passes to one for something else.
    const on = () =>
      sent &&
      now &&
      button(
        `go-on-${list}-${item}-${now.mark}`,
        'Go on with it',
        () => {
          if (takes(waits, list)) void go(sent, now.shown.passkey)
        },
        true,
      )
    const made = el(
      'div',
      'buttons',
      ...[on()].filter((made) => made !== null),
      button(`skip-${list}-${item}`, 'Leave it, run the rest', () => takes(waits, list) && void go({ send: 'skip', list, item })),
      button(`end-${list}`, 'End the list', () => takes(waits, list) && void go({ send: 'end', list })),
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
