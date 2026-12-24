// What waits on the owner as a row of cards: one in front, the edges of its neighbours beside it. He goes along it by a
// swipe, the trackpad, the arrow keys, the buttons below or a click on an edge. The browser itself scrolls the row and
// lets a card snap into place.

import { card, rest, STAYS } from './card.js'
import { el, SETTLES } from './dom.js'
import { opens, REST, stops } from './needs.js'
import { waiting } from './waiting.js'

/** @import { Parts } from './answers.js' */
/** @import { buttons } from './press.js' */
/** @import { ways } from './say/ways.js' */

/** How long after its last step a row counts as still. */
const STILL_MS = 120

/** @typedef {{ stop: string, place: HTMLElement, dot: HTMLElement, made?: ReturnType<typeof card> | ReturnType<typeof rest> }} Slot */

/** @param {string} label @param {string} sign @param {() => void} press */
function arrow(label, sign, press) {
  const made = el('button', 'button', sign)
  made.type = 'button'
  made.ariaLabel = label
  made.addEventListener('click', press)
  return made
}

/**
 * @param {ReturnType<typeof buttons>} acts
 * @param {ReturnType<typeof ways>} says
 * @param {() => void} close
 */
export function row(acts, says, close) {
  const calm = matchMedia('(prefers-reduced-motion: reduce)')
  const open = opens(acts, says)
  const cards = el('div', 'cards')
  const words = el('p', '')
  words.role = 'status'
  const dots = el('div', 'dots')
  dots.ariaHidden = 'true'
  const back = arrow('The one before', '‹', () => go(aim - 1))
  const next = arrow('The next one', '›', () => go(aim + 1))
  const dialog = el('dialog', 'row', cards, el('nav', 'along', back, dots, words, next))
  dialog.ariaLabel = 'What waits for you'
  document.body.append(dialog)

  const shut = el('button', 'button advise', 'Close')
  shut.type = 'button'
  shut.addEventListener('click', close)
  /** What stands after the last answer. */
  const end = el('div', 'end', el('p', '', 'Nothing waits for you.'), shut)

  /** The cards, in the order of his list; one that he answered keeps its place until the row closes. @type {Slot[]} */
  let slots = []
  let front = 0
  /** Where the row goes to, which a second key counts from. */
  let aim = 0
  /** @type {Parts | undefined} */
  let parts
  /** The cards where something waits. @type {string[]} */
  let left = []
  /** Whether something waited on the card in front since it came there: only then the next one comes by itself. */
  let due = false
  /** @type {ReturnType<typeof setTimeout> | undefined} */
  let passes
  /** @type {ReturnType<typeof setTimeout> | undefined} */
  let stills
  /** @type {ReturnType<typeof setTimeout> | undefined} */
  let takes

  // The card on the row's middle line is in front, also while a finger holds the row.
  const seen = new IntersectionObserver((entries) => {
    for (const { target, isIntersecting } of entries) {
      const at = slots.findIndex(({ place }) => place === target)
      if (isIntersecting && at >= 0 && at !== front) stand(at)
    }
  }, { root: cards, rootMargin: '0px -49.5%' })

  // Glass that is drawn anew at each step makes a phone stutter: there is none while the row moves.
  cards.addEventListener('scroll', () => {
    cards.classList.add('moves')
    rests()
  }, { passive: true })
  /** Once the row is still: a card drawn on the way makes the browser snap back, so a step that got lost is taken again, at once: a slow phone would lose the next glide too. */
  function rests() {
    clearTimeout(stills)
    stills = setTimeout(() => {
      cards.classList.remove('moves')
      if (aim !== front) go(aim, false)
    }, STILL_MS)
  }
  // Where he takes hold of the row himself, it goes where he moves it.
  const holds = () => void (aim = front)
  cards.addEventListener('pointerdown', holds)
  cards.addEventListener('wheel', holds, { passive: true })

  /** @param {number} at */
  function go(at, smooth = !calm.matches) {
    if (!slots[at]) return
    aim = at
    slots[at].place.scrollIntoView({ inline: 'center', block: 'nearest', behavior: smooth ? 'smooth' : 'instant' })
    rests()
  }

  /** Takes no press for a moment: one meant for what stood there before isn't the card's that comes. */
  function settle() {
    cards.inert = true
    clearTimeout(takes)
    takes = setTimeout(() => {
      cards.inert = false
      if (!dialog.contains(document.activeElement?.closest('button, a, summary, input, textarea') ?? null)) slots[front]?.place.querySelector('h2')?.focus({ preventScroll: true })
    }, SETTLES)
  }

  function stay() {
    clearTimeout(passes)
    passes = undefined
  }

  /** @param {number} at */
  function stand(at) {
    stay()
    // The chat is one for all cards, so the card that is left goes back to its tiles; what he typed is kept.
    const before = slots[front]?.made
    if (before && 'back' in before) while (before.back());
    front = aim = at
    due = false
    history.replaceState(history.state, '', `#task/${slots[at].stop}`)
    draw()
  }

  /** @param {Slot} slot @param {Parts} all */
  function fill(slot, all) {
    const task = all.tasks?.tasks.find(({ id }) => id === slot.stop)
    if (slot.stop === REST) {
      const made = /** @type {ReturnType<typeof rest>} */ (slot.made ??= rest(slot.place, acts, says, close))
      made.show(all)
    } else if (task) {
      const made = /** @type {ReturnType<typeof card>} */ (slot.made ??= card(slot.place, acts, says, close))
      made.show(task, all)
    } else {
      // No text of a task that may no longer be shown stays.
      slot.made?.clear()
      slot.made = undefined
    }
    // Each card has a title of its own; the id belongs to the card that stands alone.
    slot.place.querySelector('#card-title')?.removeAttribute('id')
  }

  /** Draws the card in front and its neighbours, and again those that were drawn before. */
  function draw() {
    if (!parts) return
    const all = parts
    // The one in front comes last: the chat tells of the card it was last shown for.
    const order = slots.map((_, at) => at).sort((a, b) => Math.abs(b - front) - Math.abs(a - front))
    for (const at of order) if (slots[at].made || Math.abs(at - front) < 2) fill(slots[at], all)
    slots.forEach(({ stop, dot, place }, at) => {
      dot.className = [at === front ? 'here' : '', left.includes(stop) ? '' : 'done'].join(' ')
      place.classList.toggle('front', at === front)
      const deck = place.firstElementChild
      if (deck instanceof HTMLElement) deck.inert = at !== front
    })
    back.disabled = front === 0
    next.disabled = front >= slots.length - 1
    const waits = left.includes(slots[front]?.stop)
    const many = waiting(all.waits).filter(open).length + (all.waits?.hidden ?? 0)
    words.textContent = !all.waits ? '' : waits ? `${many} ${many === 1 ? 'waits' : 'wait'} for you` : 'Done'
    pass(waits)
  }

  /** Once nothing waits on the card in front any more, the next one comes, unless he reads a page of it or a form. @param {boolean} waits */
  function pass(waits) {
    if (waits) due = true
    const made = slots[front]?.made
    // Without an answer nobody knows what still waits.
    if (waits || !due || !parts?.waits || (made && 'reads' in made && made.reads()) || document.querySelector('dialog.say[open]')) return stay()
    passes ??= setTimeout(() => {
      stay()
      due = false
      const ahead = slots.findIndex(({ stop }, at) => at > front && left.includes(stop))
      const to = ahead < 0 ? slots.findIndex(({ stop }) => left.includes(stop)) : ahead
      if (to < 0) return finish(true)
      settle()
      go(to)
    }, STAYS)
  }

  /** Whether nothing waits any more: one line in place of the cards. @param {boolean} over */
  function finish(over) {
    dialog.classList.toggle('over', over)
    if (over) {
      cards.replaceWith(end)
      shut.focus({ preventScroll: true })
    } else end.replaceWith(cards)
  }

  // What a form says is read before the next card comes.
  document.addEventListener('close', ({ target }) => {
    if (dialog.open && target !== dialog) draw()
  }, { capture: true })
  // A finger on an answered card keeps it there, so that the answer can be changed.
  cards.addEventListener('pointerdown', () => {
    if (!passes) return
    stay()
    due = false
  })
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
  // The gesture "back" of a phone comes without a key.
  dialog.addEventListener('cancel', (event) => {
    event.preventDefault()
    const made = slots[front]?.made
    if (!event.cancelable || !(made && 'back' in made && made.back())) close()
  })
  cards.addEventListener('click', ({ target }) => {
    const at = slots.findIndex(({ place }) => target instanceof Node && place.contains(target))
    if (at < 0) return
    if (at !== front) go(at)
    // He may have closed the page that kept the next card waiting.
    else draw()
  })

  return {
    /** @param {Parts} now @param {string} [here] the card that the address names */
    show(now, here) {
      parts = now
      if (now.waits) left = stops(now, open)
      for (const stop of left) {
        if (slots.some((slot) => slot.stop === stop)) continue
        const slot = { stop, place: el('div', 'slot'), dot: el('i', '') }
        slots.push(slot)
        cards.append(slot.place)
        dots.append(slot.dot)
        seen.observe(slot.place)
      }
      if (left.length && !cards.isConnected) finish(false)
      if (dialog.open) return draw()
      // Without an answer nobody knows whether something waits.
      if (!slots.length && !now.waits) return
      dialog.showModal()
      // The window gives the focus to its first button.
      if (document.activeElement instanceof HTMLElement) document.activeElement.blur()
      if (!slots.length) return finish(true)
      front = Math.max(0, slots.findIndex(({ stop }) => stop === here))
      stand(front)
      go(front, false)
      settle()
    },
    hide() {
      if (!dialog.open) return
      stay()
      clearTimeout(takes)
      clearTimeout(stills)
      cards.inert = false
      cards.classList.remove('moves')
      front = aim = 0
      dialog.close()
      seen.disconnect()
      if (!cards.isConnected) finish(false)
      // No text of a task that may no longer be shown stays in the page.
      slots.forEach(({ made }) => made?.clear())
      slots = []
      left = []
      cards.replaceChildren()
      dots.replaceChildren()
    },
  }
}
