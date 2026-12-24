// The arrows at the edge: what lies outside, each a way there. The sun comes first, then what waits on the owner.

import { el } from '../dom.js'
import { within } from '../map/camera.js'
import { free } from './titles.js'

/** @import { Box } from './titles.js' */
/** @typedef {{ w: number, h: number, top: number, foot: number }} Room the screen, and how far what lies over its top and its foot reaches in */
/** @typedef {{ words: string, asks: boolean, x: number, y: number, go: () => void }} Outside x, y: its direction from the middle of the screen */

const MOST = 6
const MARGIN = 24
const HIGH = 44
/** How far an arrow moves along the edge at a time when its place is taken, and how often each way. */
const SLIDE = 40
const SLIDES = 8

export function arrows() {
  const layer = el('div', 'space-arrows')
  const all = Array.from({ length: MOST }, () => {
    const head = el('i', '')
    const words = el('span', '')
    const button = el('button', 'space-arrow', head, words)
    const one = { button, head, words, go: () => {}, wide: 0 }
    button.type = 'button'
    button.hidden = true
    button.addEventListener('click', () => one.go())
    layer.append(button)
    return one
  })

  return {
    layer,
    /**
     * @param {Outside[]} outside the most important first
     * @param {Room} room
     * @param {Box[]} covered
     */
    draw(outside, room, covered) {
      const shown = all.map((one, i) => {
        const to = outside[i]
        if (!to) return undefined
        if (one.words.textContent !== to.words) {
          one.words.textContent = to.words
          one.wide = 0
        }
        one.go = to.go
        if (one.button.hidden) one.button.hidden = false
        one.button.classList.toggle('space-asks', to.asks)
        return to
      })
      for (const one of all) if (!one.button.hidden) one.wide ||= one.button.offsetWidth
      const taken = [...covered]
      all.forEach(({ button, head, wide }, i) => {
        const to = shown[i]
        const box = to && beside(crossing(to, room, wide), room, taken)
        if (button.hidden === !!box) button.hidden = !box
        if (!to || !box) return
        taken.push(box)
        button.classList.toggle('space-right', to.x > 0)
        button.style.transform = `translate(${Math.round(box.x)}px, ${Math.round(box.y)}px)`
        head.style.transform = `rotate(${Math.round((Math.atan2(to.y, to.x) * 180) / Math.PI + 45)}deg)`
      })
    },
  }
}

/** Where the way there crosses the edge. @param {Outside} to @param {Room} room @param {number} wide @returns {Box} */
function crossing({ x, y }, { w, h, top: over, foot }, wide) {
  const high = h / 2 - MARGIN - (y < 0 ? over : foot)
  const run = Math.min((w / 2 - MARGIN) / Math.max(Math.abs(x), 1e-6), high / Math.max(Math.abs(y), 1e-6))
  const left = within(w / 2 + x * run - (x > 0 ? wide : 0), 8, w - 8 - wide)
  const top = within(h / 2 + y * run - HIGH / 2, over + 8, h - foot - 8 - HIGH)
  return { x: left, y: top, right: left + wide, bottom: top + HIGH }
}

/** The free place next to it along the same edge, none when all are taken. @param {Box} box @param {Room} room @param {Box[]} taken */
function beside(box, { w, h, top, foot }, taken) {
  const upright = box.y > top + 8 && box.bottom < h - foot - 8
  for (let i = 0; i < 2 * SLIDES; i++) {
    const by = Math.ceil(i / 2) * (i % 2 ? 1 : -1)
    const x = box.x + (upright ? 0 : by * SLIDE)
    const y = box.y + (upright ? by * HIGH : 0)
    const moved = { x, y, right: box.right + x - box.x, bottom: box.bottom + y - box.y }
    if (x >= 8 && y >= top + 8 && moved.right <= w - 8 && moved.bottom <= h - foot - 8 && free(moved, taken)) return moved
  }
  return undefined
}
