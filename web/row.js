// What waits on the owner as a row of cards: one in front, the edges of its neighbours beside it. He goes along it by a
// swipe, the trackpad, the arrow keys or a click on an edge. The browser itself scrolls it and lets a card snap into place.

import { card, rest, STAYS } from './card.js'
import { el, SETTLES } from './dom.js'
import { opens, REST, stops } from './needs.js'

/** @import { Parts } from './answers.js' */
/** @import { buttons } from './press.js' */
/** @import { ways } from './say/ways.js' */

/** @typedef {{ stop: string, place: HTMLElement, dot: HTMLElement, made?: ReturnType<typeof card> | ReturnType<typeof rest> }} Slot */

/**
 * @param {ReturnType<typeof buttons>} acts
 * @param {ReturnType<typeof ways>} says
 * @param {{ close: () => void, over: () => void, stands: (stop: string) => void }} page what closes the row, what tells
 *   that nothing waits any more, and what hears which card is in front
 */
export function row(acts, says, { close, over, stands }) {
  const calm = matchMedia('(prefers-reduced-motion: reduce)')
  const open = opens(acts, says)
  const cards = el('div', 'cards')
  const words = el('p', '')
  words.role = 'status'
  const dots = el('div', 'dots')
  dots.ariaHidden = 'true'
  const dialog = el('dialog', 'row', cards, el('div', 'foot', dots, words))
  dialog.ariaLabel = 'What waits for you'
  document.body.append(dialog)

  /** The cards, in the order of his list; one that he answered keeps its place until the row closes. @type {Slot[]} */
  let slots = []
  let front = 0
  /** Where the row goes to, which a second key counts from. */
  let aim = 0
  /** @type {Parts | undefined} */
  let parts
  /** What still waits. @type {string[]} */
  let left = []
  /** @type {ReturnType<typeof setTimeout> | undefined} */
  let passes

  // The card on the row's middle line is in front, also while a finger holds the row.
  const seen = new IntersectionObserver((entries) => {
    for (const { target, isIntersecting } of entries) {
      const at = slots.findIndex(({ place }) => place === target)
      if (isIntersecting && at >= 0 && at !== front) stand(at)
    }
  }, { root: cards, rootMargin: '0px -49.5%' })

  /** @param {number} at */
  function go(at, smooth = !calm.matches) {
    if (!slots[at]) return
    aim = at
    slots[at].place.scrollIntoView({ inline: 'center', block: 'nearest', behavior: smooth ? 'smooth' : 'instant' })
  }

  /** @param {number} at */
  function stand(at) {
    clearTimeout(passes)
    passes = undefined
    // The chat is one for all cards, so the card that is left goes back to its tiles; what he typed is kept.
    const before = slots[front]?.made
    if (before && 'back' in before) before.back()
    front = aim = at
    stands(slots[at].stop)
    draw()
  }

  /** Draws the card in front and its neighbours, and again those that were drawn before. */
  function draw() {
    if (!parts) return
    const all = parts
    // The one in front comes last: the chat is one for all cards, and tells of the card it was last shown for.
    const order = slots.map((_, at) => at).sort((a, b) => Math.abs(b - front) - Math.abs(a - front))
    for (const at of order) {
      const slot = slots[at]
      if (!slot.made && Math.abs(at - front) > 1) continue
      const task = all.tasks?.tasks.find(({ id }) => id === slot.stop)
      if (slot.stop === REST) {
        const made = /** @type {ReturnType<typeof rest>} */ (slot.made ??= rest(slot.place, acts, says, close))
        made.show(all)
      } else if (task) {
        const made = /** @type {ReturnType<typeof card>} */ (slot.made ??= card(slot.place, acts, says, close))
        made.show(task, all)
      }
      const deck = slot.place.firstElementChild
      if (deck instanceof HTMLElement) deck.inert = at !== front
    }
    slots.forEach(({ stop, dot, place }, at) => {
      dot.className = [at === front ? 'here' : '', left.includes(stop) ? '' : 'done'].join(' ')
      place.classList.toggle('front', at === front)
    })
    const waits = left.includes(slots[front]?.stop)
    words.textContent = waits ? `${left.length} ${left.length === 1 ? 'waits' : 'wait'} for you` : 'Done'
    pass(waits)
  }

  /** Once nothing waits on the card in front, the next one comes, unless he reads a page of it. @param {boolean} waits */
  function pass(waits) {
    const { made } = slots[front] ?? {}
    if (waits || (made && 'reads' in made && made.reads()) || document.querySelector('dialog.say[open]')) {
      clearTimeout(passes)
      passes = undefined
      return
    }
    passes ??= setTimeout(() => {
      passes = undefined
      const waiting = slots.map((_, at) => at).filter((at) => left.includes(slots[at].stop))
      const next = waiting.find((at) => at > front) ?? waiting[0]
      if (next === undefined) return over()
      // A press meant for the card that goes isn't taken by the one that comes.
      cards.inert = true
      go(next)
      setTimeout(() => { cards.inert = false }, SETTLES)
    }, STAYS)
  }

  addEventListener('keydown', (event) => {
    // Without a focus the key goes to the page; a form over the row has its own keys.
    if (!dialog.open || document.querySelector('dialog.say[open]')) return
    const made = slots[front]?.made
    if (event.key === 'Escape') {
      event.preventDefault()
      event.stopPropagation()
      if (made && 'back' in made && made.back()) draw()
      else close()
      return
    }
    const step = { ArrowLeft: -1, ArrowRight: 1 }[event.key]
    if (!step || event.metaKey || event.altKey || event.ctrlKey) return
    // In a text and at the slider the arrows are its own.
    if (event.target instanceof Element && event.target.closest('input, textarea, select')) return
    event.preventDefault()
    go(aim + step)
  }, { capture: true })
  dialog.addEventListener('cancel', (event) => {
    event.preventDefault()
    if (!event.cancelable) close()
  })
  cards.addEventListener('click', ({ target }) => {
    const at = slots.findIndex(({ place }) => target instanceof Node && place.contains(target))
    if (at >= 0 && at !== front) go(at)
    else if (at >= 0) draw()
  })

  return {
    /** @param {Parts} now @param {string} here the stop that the address names */
    show(now, here) {
      parts = now
      // Without an answer nobody knows what still waits.
      if (now.waits) left = stops(now, open)
      for (const stop of left) {
        if (slots.some((slot) => slot.stop === stop)) continue
        const slot = { stop, place: el('div', 'slot'), dot: el('i', '') }
        slots.push(slot)
        cards.append(slot.place)
        dots.append(slot.dot)
        seen.observe(slot.place)
      }
      if (!slots.length) return close()
      const first = !dialog.open
      if (first) {
        dialog.showModal()
        front = aim = Math.max(0, slots.findIndex(({ stop }) => stop === here))
      }
      draw()
      if (first) go(front, false)
    },
    hide() {
      clearTimeout(passes)
      passes = undefined
      if (dialog.open) dialog.close()
      seen.disconnect()
      slots.forEach(({ made }) => made?.clear())
      slots = []
      cards.replaceChildren()
      dots.replaceChildren()
    },
  }
}
