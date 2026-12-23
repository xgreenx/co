// The tasks as bubbles, one after the other in the owner's order.

import { el } from '../dom.js'
import { waiting } from '../waiting.js'

/** @import { Parts, Shape, Task } from '../answers.js' */

/**
 * How high water stands in a circle when it covers `share` of its area, from 0 to 1.
 * @param {number} share
 */
export function level(share) {
  if (share <= 0) return 0
  if (share >= 1) return 1
  let low = -1
  let high = 1
  for (let i = 0; i < 30; i++) {
    const middle = (low + high) / 2
    if ((Math.acos(middle) - middle * Math.sqrt(1 - middle * middle)) / Math.PI > share) low = middle
    else high = middle
  }
  return (1 - low) / 2
}

/**
 * @param {Task} task
 * @param {number} asks how many of it wait on the owner
 */
function tone(task, asks) {
  if (!task.filled) return 'pending'
  if (task.filled.done >= task.filled.all) return 'idle'
  if (task.prs.some((pr) => pr.move === 'reviewers')) return 'review'
  const stands = !asks && !task.prs.length && !task.rows.some((row) => row.owners.length)
  return stands ? 'stale' : 'work'
}

/**
 * @param {HTMLElement} place
 * @param {(task: string) => void} open
 * @returns {Shape}
 */
export function bubbles(place, open) {
  place.classList.add('shape-bubbles')
  /** @type {Map<string, ReturnType<typeof bubble>>} */
  const drawn = new Map()
  const none = el('p', 'none quiet')

  /** @param {string} id */
  function bubble(id) {
    const percent = el('b', '')
    const name = el('strong', '')
    const people = el('span', '')
    const sign = el('span', 'sign')
    const button = el('button', '', el('i', 'glass', el('i', 'water')), percent, name, people, sign)
    button.type = 'button'
    button.addEventListener('click', () => open(id))
    return { button, percent, name, people, sign }
  }

  return {
    /** @param {Parts} parts */
    update({ tasks, waits }) {
      none.textContent = tasks ? 'No open task.' : tasks === null ? 'The tasks have no answer now.' : 'Reading the tasks…'
      const order = [...(tasks ?? [])].sort(
        (a, b) => (a.rank ?? Infinity) - (b.rank ?? Infinity) || a.id.localeCompare(b.id),
      )
      const ids = new Set(order.map((task) => task.id))
      for (const [id, { button }] of drawn) {
        if (!ids.has(id)) {
          button.remove()
          drawn.delete(id)
        }
      }
      if (order.length) none.remove()
      else place.append(none)

      order.forEach((task, i) => {
        const parts = drawn.get(task.id) ?? bubble(task.id)
        drawn.set(task.id, parts)
        const { button, percent, name, people, sign } = parts
        const asks = waiting(waits).filter((wait) => wait.task === task.id).length
        const on = [...new Set(task.rows.flatMap((row) => row.owners))]
        const share = task.filled && task.filled.all ? task.filled.done / task.filled.all : undefined

        button.className = `bubble ${tone(task, asks)}`
        button.style.setProperty('--full', level(share ?? 0).toFixed(3))
        percent.hidden = share === undefined
        percent.replaceChildren(`${Math.floor((share ?? 0) * 100)}`, el('small', '', '%'))
        name.textContent = task.title
        people.textContent = on.join(', ')
        sign.hidden = asks === 0
        sign.textContent = `${asks}`
        button.ariaLabel = [
          task.title,
          share === undefined ? 'no plan to count' : `${Math.floor(share * 100)} percent done`,
          ...(on.length ? [`on it: ${on.join(', ')}`] : []),
          ...(asks ? [`${asks} ${asks === 1 ? 'waits' : 'wait'} on you`] : []),
        ].join(', ')
        // Moving a focused button takes its focus away, so only one that stands elsewhere moves.
        if (place.children[i] !== button) place.insertBefore(button, place.children[i] ?? null)
      })
    },
    close() {
      place.classList.remove('shape-bubbles')
      place.replaceChildren()
      drawn.clear()
    },
  }
}
