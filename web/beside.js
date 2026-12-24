// The card beside the space: at its right or its left, as wide as its edge was dragged. Both are kept in this browser.
// In a narrow window the card takes the whole window, and a swipe to the right closes it.

import { el } from './dom.js'

const KEPT = 'beside'
/** The parts of the window's width that the card may take. */
const LEAST = 0.3
const MOST = 0.7
/** What a press of an arrow key gives or takes. */
const STEP = 0.02
/** A finger closes the card once it went so far, px. */
const FAR = 90
/** From here on a finger that moves means a swipe, px. */
const MEANT = 12

/** @typedef {{ side: 'left' | 'right', share: number }} Stand */

/** @returns {Stand} */
function kept() {
  try {
    const { side, share } = JSON.parse(localStorage.getItem(KEPT) ?? '')
    if (side === 'left' || side === 'right') return { side, share: within(share) }
  } catch {
    // Nothing was kept, or nothing that reads.
  }
  return { side: 'right', share: 0.5 }
}

/** @param {number} share */
const within = (share) => Math.min(MOST, Math.max(LEAST, Number(share) || 0.5))

/**
 * @param {HTMLDialogElement} dialog
 * @param {HTMLElement} head what the card stands under
 * @param {(covers: { left: number, right: number }, held: boolean) => void} cover hears what the card covers of the view
 * @param {() => void} close
 */
export function beside(dialog, head, cover, close) {
  const wide = matchMedia('(min-width: 60rem)')
  const root = document.documentElement
  const edge = el('div', 'edge-grip')
  edge.role = 'separator'
  edge.tabIndex = 0
  edge.ariaLabel = 'Width of the card'
  edge.ariaOrientation = 'vertical'
  const over = el('button', 'edge-over', '⇄')
  over.type = 'button'
  over.ariaLabel = over.title = 'To the other side'
  const place = el('div', 'edge-of-card', edge, over)
  place.hidden = true
  dialog.after(place)
  let { side, share } = kept()
  let on = false

  /** @param {boolean} [held] whether the view keeps what is seen in its place */
  function draw(held = false) {
    const px = Math.round(share * innerWidth)
    root.style.setProperty('--card-share', `${px}px`)
    root.style.setProperty('--card-top', `${Math.round(head.getBoundingClientRect().bottom)}px`)
    root.dataset.card = side
    edge.ariaValueNow = `${Math.round(share * 100)}`
    cover({ left: 0, right: 0, [side]: px }, held)
  }
  function keep() {
    localStorage.setItem(KEPT, JSON.stringify({ side, share }))
  }
  const sized = new ResizeObserver(() => draw())

  edge.addEventListener('pointerdown', (event) => {
    event.preventDefault()
    edge.setPointerCapture(event.pointerId)
  })
  edge.addEventListener('pointermove', (event) => {
    if (!edge.hasPointerCapture(event.pointerId)) return
    const at = event.clientX / innerWidth
    share = within(side === 'right' ? 1 - at : at)
    draw()
  })
  edge.addEventListener('lostpointercapture', keep)
  edge.addEventListener('keydown', (event) => {
    const way = { ArrowLeft: -1, ArrowRight: 1 }[event.key]
    if (!way) return
    event.preventDefault()
    share = within(share + way * STEP * (side === 'right' ? -1 : 1))
    draw()
    keep()
  })
  over.addEventListener('click', () => {
    side = side === 'right' ? 'left' : 'right'
    draw()
    keep()
  })

  /** Where a finger came down on the card. @type {{ id: number, x: number, y: number, swipes: boolean } | undefined} */
  let down
  dialog.addEventListener('pointerdown', ({ target, pointerType, pointerId: id, clientX: x, clientY: y }) => {
    // A field takes the finger's way itself: a slider its value, a text its marks.
    const field = target instanceof Element && target.closest('input, textarea')
    down = !on && pointerType === 'touch' && !field ? { id, x, y, swipes: false } : undefined
  })
  dialog.addEventListener('pointermove', ({ pointerId, clientX, clientY }) => {
    if (down?.id !== pointerId) return
    const right = clientX - down.x
    down.swipes ||= right > MEANT && right > 1.5 * Math.abs(clientY - down.y)
    if (down.swipes) dialog.style.translate = `${Math.max(0, right)}px`
  })
  for (const end of /** @type {const} */ (['pointerup', 'pointercancel']))
    dialog.addEventListener(end, ({ pointerId, clientX }) => {
      if (down?.id !== pointerId) return
      const goes = end === 'pointerup' && down.swipes && clientX - down.x > FAR
      down = undefined
      dialog.style.translate = ''
      if (goes) close()
    })

  return {
    /** Whether the card stands beside. */
    on: () => on,
    /** Opens the card, beside the area where it may and there is room. @param {boolean} may */
    show(may) {
      const now = may && wide.matches
      if (dialog.open && now === on) return
      if (on) this.hide()
      else dialog.close()
      on = now
      place.hidden = !on
      if (!on) {
        delete root.dataset.card
        return dialog.showModal()
      }
      draw(true)
      sized.observe(head)
      sized.observe(root)
      dialog.show()
    },
    hide() {
      sized.disconnect()
      if (on) cover({ left: 0, right: 0 }, true)
      on = false
      place.hidden = true
      delete root.dataset.card
      dialog.close()
    },
    /** Tells a new view what the card covers. */
    again() {
      if (on) draw()
    },
    /** @param {() => void} hear */
    turns: (hear) => wide.addEventListener('change', hear),
  }
}
