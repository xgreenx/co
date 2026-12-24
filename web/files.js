// The files of what was said: a picture in its place, any other by its name and size.

import { el } from './dom.js'
import { inSight } from './say/words.js'
import { bytes } from './source.js'

/** @import { Attached } from './answers.js' */

const PICTURES = ['png', 'jpeg', 'webp', 'gif']

/** @param {number} bytes */
export const size = (bytes) =>
  bytes < 1_000 ? `${bytes} bytes` : bytes < 1_000_000 ? `${Math.ceil(bytes / 1_000)} KB` : `${Math.ceil(bytes / 1_000_000)} MB`

/** A picture is fetched once it comes into sight. @type {WeakMap<Element, () => void>} */
const unseen = new WeakMap()
const sight = new IntersectionObserver((seen) => {
  for (const { isIntersecting, target } of seen) {
    if (!isIntersecting) continue
    sight.unobserve(target)
    unseen.get(target)?.()
  }
})

/** @param {Attached} file */
function one({ sum, name, kind, size: length }) {
  const link = el('a', '')
  link.href = `/files/${sum}`
  link.target = '_blank'
  link.rel = 'noreferrer'
  const named = [el('span', 'name', ...inSight(name)), el('small', 'quiet', size(length))]
  if (!PICTURES.includes(kind)) {
    // The browser shows a text and saves the rest.
    if (kind !== 'text') link.download = name
    link.append(...named)
    return el('li', '', link)
  }
  link.className = 'picture'
  link.ariaLabel = name
  unseen.set(link, async () => {
    const shown = el('img', '')
    shown.alt = name
    const free = () => URL.revokeObjectURL(shown.src)
    const none = () => {
      link.className = ''
      link.replaceChildren(...named)
    }
    shown.addEventListener('load', free)
    shown.addEventListener('error', () => (free(), none()))
    const picture = await bytes(sum).catch(() => null)
    if (!picture) return none()
    shown.src = URL.createObjectURL(picture)
    link.append(shown)
  })
  sight.observe(link)
  return el('li', '', link)
}

/** The pictures first, then the others. @param {Attached[]} files */
export function attached(files) {
  const { pictures = [], others = [] } = Object.groupBy(files, ({ kind }) => (PICTURES.includes(kind) ? 'pictures' : 'others'))
  return [pictures, others].filter((some) => some.length).map((some) => el('ul', 'files', ...some.map(one)))
}
