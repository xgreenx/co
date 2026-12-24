// What lies behind the glass of a card: the planet of its task, large and out of focus.

import { el } from './dom.js'
import { COLOURS, kind } from './planets.js'

/** @import { Kind } from './planets.js' */

/** The pictures that were fetched. @type {Map<Kind, Promise<ImageBitmap>>} */
const pictures = new Map()

/** @param {Kind} which */
async function fetched(which) {
  const answer = await fetch(`/planets/${which}.webp`)
  if (!answer.ok) throw new Error(`the picture of the planet: ${answer.status}`)
  return createImageBitmap(await answer.blob())
}

/** @param {Kind} which */
function picture(which) {
  const known = pictures.get(which)
  if (known) return known
  const asked = fetched(which)
  pictures.set(which, asked)
  // Asked for again with the next card.
  asked.catch(() => pictures.delete(which))
  return asked
}

/** Gives a card the colours of a kind; a card without a planet has those of `swirl`. @param {HTMLElement} card @param {Kind} [which] */
export function dress(card, which = 'swirl') {
  for (const [name, colour] of Object.entries(COLOURS[which])) card.style.setProperty(`--${name}`, colour)
}

/** The planet, and the colours it gives to the card. @param {() => HTMLElement} card */
export function behind(card) {
  const place = el('canvas', 'planet')
  place.ariaHidden = 'true'
  /** @type {Kind | undefined} */
  let shown
  return {
    place,
    /** @param {string} id the task's */
    show(id) {
      const which = kind(id)
      if (which === shown) return
      shown = which
      dress(card(), which)
      place.classList.remove('there')
      picture(which).then((drawn) => {
        if (which !== shown) return
        Object.assign(place, { width: drawn.width, height: drawn.height })
        place.getContext('2d')?.drawImage(drawn, 0, 0)
        place.classList.add('there')
        // Without its picture the card has its colours alone.
      }, () => {})
    },
  }
}
