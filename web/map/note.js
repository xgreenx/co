// The note on the map that says what a member does right now.

import { doing } from '../doing.js'
import { el } from '../dom.js'
import { nameOf } from '../named.js'

/** @import { Parts } from '../answers.js' */

/** The space between a planet and the note, px. */
const GAP = 10

/**
 * The note beside a planet: what the member under the pointer does, or, where the keyboard stands on the planet, what
 * each member named on it does. Escape takes it away.
 * @param {HTMLElement} place
 * @param {() => Parts} parts
 * @param {AbortSignal} signal
 */
export function noted(place, parts, signal) {
  const note = el('div', 'map-note')
  note.id = 'map-note'
  note.hidden = true
  note.role = 'tooltip'
  place.append(note)
  /** The planet it stands beside. @type {HTMLElement | null} */
  let planet = null
  /** @type {string[]} */
  let names = []

  /** Beside the planet and its sign, where the place has room. */
  function move() {
    if (!planet) return
    const box = place.getBoundingClientRect()
    const own = planet.getBoundingClientRect()
    const sign = planet.querySelector('.sign:not([hidden])')?.getBoundingClientRect() ?? own
    const top = Math.min(own.top, sign.top) - box.top
    const right = Math.max(own.right, sign.right) - box.left
    const [left, bottom] = [own.left - box.left, own.bottom - box.top]
    const { offsetWidth: width, offsetHeight: height } = note
    /** @param {number} at @param {number} most */
    const within = (at, most) => Math.max(0, Math.min(at, most))
    const x = within((left + right - width) / 2, box.width - width)
    const y = within((top + bottom - height) / 2, box.height - height)
    const spots = [[x, top - GAP - height], [x, bottom + GAP], [left - GAP - width, y], [right + GAP, y]]
    const [across, down] = spots.find(([x, y]) => x >= 0 && y >= 0 && x + width <= box.width && y + height <= box.height) ?? [x, 0]
    note.style.transform = `translate(${across}px, ${down}px)`
  }

  function hide() {
    planet?.removeAttribute('aria-describedby')
    planet = null
    note.hidden = true
  }

  function fill() {
    note.replaceChildren(...names.flatMap((name) => [el('strong', '', nameOf(name)), doing(name, parts())]))
    move()
  }

  /** @param {HTMLElement} beside @param {string[]} members */
  function show(beside, members) {
    hide()
    if (!members.length) return
    planet = beside
    names = members
    planet.setAttribute('aria-describedby', note.id)
    note.hidden = false
    fill()
  }

  /** The names on a planet. @param {Element} planet */
  const on = (planet) => [...planet.querySelectorAll('[data-member]')].map((word) => /** @type {HTMLElement} */ (word).dataset.member ?? '')
  /** The planet that the keyboard stands on. */
  const focused = () => {
    const at = document.activeElement
    return at instanceof HTMLElement && at.matches('.map-planet:focus-visible') && place.contains(at) ? at : null
  }
  const back = () => {
    const at = focused()
    if (at) show(at, on(at))
    else hide()
  }

  /** The name under the pointer. @param {Element | null} word */
  const under = (word) => {
    const beside = word?.closest('.map-planet')
    if (word instanceof HTMLElement && beside instanceof HTMLElement) show(beside, [word.dataset.member ?? ''])
  }

  place.addEventListener('pointerover', ({ target, pointerType }) => {
    if (pointerType === 'mouse' && target instanceof Element) under(target.closest('[data-member]'))
  }, { signal })
  place.addEventListener('pointerout', ({ target }) => {
    if (target instanceof Element && target.closest('[data-member]')) back()
  }, { signal })
  place.addEventListener('focusin', back, { signal })
  place.addEventListener('focusout', hide, { signal })
  // Before the page's own Escape, which closes the card.
  addEventListener('keydown', (event) => {
    if (event.key !== 'Escape' || note.hidden) return
    event.stopImmediatePropagation()
    hide()
  }, { signal, capture: true })

  // The keyboard may stand on a planet already, or the pointer on a name.
  back()
  under(place.querySelector('[data-member]:hover'))

  return {
    move,
    /** With new answers. */
    update() {
      if (planet && !planet.isConnected) hide()
      if (planet) fill()
    },
  }
}
