// The line at the hand: whom the mouse would take, and what letting go would do.

import { el } from '../dom.js'

/** @import { view } from './view.js' */
/** @typedef {{ x: number, y: number }} Point */

/** So far over the pointer, clear of a finger, px. */
const OVER = { mouse: 26, touch: 64 }
const TOP = 24
const AIR = 6
const TOLD_MS = 4000

/** @param {DOMRect} a @param {DOMRect} b */
const meet = (a, b) => a.left < b.right && a.right > b.left && a.top < b.bottom && a.bottom > b.top

/**
 * @param {HTMLElement} sky
 * @param {ReturnType<typeof view>} V
 * @param {() => HTMLElement[]} titles the words that give way to it
 * @param {HTMLElement} sun the words that it gives way to
 */
export function line(sky, V, titles, sun) {
  const words = el('span', 'space-carry')
  words.ariaLive = 'polite'
  words.hidden = true
  sky.append(words)
  let telling = 0
  /** @type {HTMLElement[]} */
  let covered = []

  /** @param {string} text @param {Point} q @param {boolean} touch */
  function write(text, { x, y }, touch) {
    clearTimeout(telling)
    telling = 0
    // Set only when it changes: a reader says it anew each time.
    if (words.textContent !== text) words.textContent = text
    words.hidden = false
    const half = words.offsetWidth / 2 + 8
    const at = Math.min(Math.max(x, half), Math.max(V.size.w - half, half))
    /** @param {number} high */
    const put = (high) => { words.style.transform = `translate(${at}px, ${Math.max(high, TOP)}px) translate(-50%, -50%)` }
    put(y - OVER[touch ? 'touch' : 'mouse'])
    return put
  }

  return {
    /** Beside a mouse that rests. @param {string} text @param {Point} q */
    name(text, q) {
      if (!telling) write(text, q, false)
    },
    /** While something is in the hand. @param {string} text @param {Point} q @param {boolean} touch */
    say(text, q, touch) {
      const put = write(text, q, touch)
      const number = sun.getBoundingClientRect()
      const box = words.getBoundingClientRect()
      if (!sun.classList.contains('space-unseen') && meet(box, number)) put(number.top - sky.getBoundingClientRect().top - box.height / 2 - AIR)
    },
    /** For a while, with nothing in the hand. @param {string} text @param {Point} q @param {boolean} touch */
    tell(text, q, touch) {
      write(text, q, touch)
      telling = window.setTimeout(() => {
        telling = 0
        words.hidden = true
      }, TOLD_MS)
    },
    hide() {
      if (!telling) words.hidden = true
    },
    /** The words that it lies on give way, and these. @param {(HTMLElement | undefined)[]} [own] without them all come back */
    cover(own) {
      const box = words.getBoundingClientRect()
      const now = own ? [...new Set([...own.filter((one) => !!one), ...titles().filter((one) => meet(one.getBoundingClientRect(), box))])] : []
      for (const one of covered) if (!now.includes(one)) one.classList.remove('space-covered')
      for (const one of now) one.classList.add('space-covered')
      covered = now
    },
    close: () => clearTimeout(telling),
  }
}
