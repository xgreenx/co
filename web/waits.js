// The page of all that waits on the owner: each opens where it stands.

import { called, el, moment, once } from './dom.js'
import { waiting, whole } from './waiting.js'

/** @import { Parts } from './answers.js' */
/** @import { buttons } from './press.js' */

/**
 * @param {HTMLElement} view
 * @param {ReturnType<typeof buttons>} acts
 * @param {HTMLElement} above what stands over the list
 */
export function waits(view, acts, above) {
  const place = el('div', '')
  /** @type {Map<string, { item: HTMLDetailsElement, what: HTMLElement, task: HTMLElement, body: HTMLElement }>} */
  const drawn = new Map()
  const note = el('p', 'none quiet')
  place.append(note)
  const off = el('summary', '')
  const back = el('ul', '')
  const later = el('details', 'later', off, back)
  view.append(above, place)

  /** @param {string} key */
  function make(key) {
    const what = el('strong', '')
    const task = el('span', 'quiet')
    const body = el('div', '')
    const title = el('summary', '', what, task)
    // It takes the focus of a button that is gone, with the key still held.
    title.addEventListener('keydown', once)
    const item = el('details', 'ask', title, body)
    // The browser closes the one that was open.
    item.name = 'waits'
    item.id = `waits-${key}`
    const made = { item, what, task, body }
    drawn.set(key, made)
    return made
  }

  return {
    /**
     * @param {Parts} parts
     * @param {string} [named] the one to open first
     */
    update(parts, named) {
      const all = waiting(parts.waits)
      const first = drawn.size === 0
      const hidden = parts.waits?.hidden ?? 0
      const unread = parts.waits?.unread ?? 0
      const missing = [
        ...(hidden ? [`${hidden} more ${hidden === 1 ? 'waits' : 'wait'} whose words are not shown here.`] : []),
        ...(unread ? [`${unread} ${unread === 1 ? 'task' : 'tasks'} can’t be read, so more may wait.`] : []),
      ]
      note.textContent = parts.waits
        ? missing.join(' ') || (all.length ? '' : 'Nothing waits on you.')
        : parts.waits === null
          ? 'What waits on you has no answer now.'
          : 'Reading what waits on you\u2026'
      const keys = new Set(all.map((wait) => wait.key))
      for (const [key, { item }] of drawn) {
        if (!keys.has(key)) {
          item.remove()
          drawn.delete(key)
        }
      }
      all.forEach((wait, i) => {
        const { item, what, task, body } = drawn.get(wait.key) ?? make(wait.key)
        what.textContent = wait.what
        const its = parts.tasks?.tasks.find((one) => one.id === wait.task)
        task.textContent = its ? called(its) : ''
        const fresh = el('div', '', ...whole(wait, parts, wait.n === undefined ? undefined : acts.of(wait.n, item.open)))
        // The same words stay as they are, and with them the focus on a link.
        if (!fresh.isEqualNode(body)) {
          const focused = body.contains(document.activeElement) ? document.activeElement : null
          body.replaceChildren(...fresh.childNodes)
          if (focused) (like(focused, body) ?? item.querySelector('summary'))?.focus({ preventScroll: true })
        }
        if (place.children[i] !== item) place.insertBefore(item, place.children[i] ?? null)
        if (first && (named && keys.has(named) ? wait.key === named : i === 0)) item.open = true
      })
      const { later: put = [], later_hidden: more = 0 } = parts.waits ?? {}
      if (!put.length && !more) return later.remove()
      off.textContent = [`${put.length + more} put off`, ...(put[0] ? [`the next comes back at ${moment(put[0].until)}`] : [])].join(', ')
      back.replaceChildren(
        ...put.map(({ what, until }) => el('li', '', el('strong', '', what), el('span', 'quiet', `Comes back at ${moment(until)}`))),
        ...(more ? [el('li', 'quiet', `${more} more ${more === 1 ? 'is' : 'are'} put off whose words are not shown here.`)] : []),
      )
      if (!later.isConnected) view.append(later)
    },
    /** @param {string} key */
    show(key) {
      const item = drawn.get(key)?.item
      if (!item) return
      item.open = true
      item.scrollIntoView({ block: 'start' })
    },
  }
}

/**
 * What takes the focus from one drawn before: a button for a button, and the same link for a link. A link never gives
 * it to the button, which the space bar would press.
 * @param {Element} before
 * @param {HTMLElement} body
 * @returns {HTMLElement | null | undefined}
 */
function like(before, body) {
  if (before instanceof HTMLButtonElement) return body.querySelector('button')
  if (!(before instanceof HTMLAnchorElement)) return undefined
  return [...body.querySelectorAll('a')].find((one) => one.href === before.href && one.textContent === before.textContent)
}
