// A task as a planet: how large it is, what it says, and its button.

import { called, el } from '../dom.js'
import { nameOf } from '../named.js'
import { ORBITS } from '../orbits.js'

/** @import { Task } from '../answers.js' */
/** @import { Body, Place } from './places.js' */

/** @param {Task} task */
const people = (task) => [...new Set(task.rows.flatMap((row) => row.owners))]

/**
 * @param {Task} task
 * @param {number} asks how many of it wait on the owner
 */
function tone(task, asks) {
  if (!task.filled) return 'pending'
  if (task.filled.done >= task.filled.all) return 'idle'
  if (task.prs.some((pr) => pr.move === 'reviewers')) return 'review'
  return !asks && !task.prs.length && !people(task).length ? 'stale' : 'work'
}

/**
 * Nobody is on it, nothing of it waits, and its turn is far: such a planet is small.
 * @param {Task} task
 * @param {number} asks
 */
const quiet = (task, asks) => !asks && !people(task).length && task.orbit !== 'now' && task.orbit !== 'next'

/**
 * @param {Task} task
 * @param {number} asks
 * @returns {Body}
 */
export function body(task, asks) {
  const { id, orbit, filled } = task
  if (quiet(task, asks)) return { id, orbit, radius: filled && filled.done >= filled.all ? 50 : 62, room: 22 }
  const near = orbit === 'now' || orbit === 'next'
  return { id, orbit, radius: Math.min(near ? 116 : 88, 84 + Math.round(3 * Math.sqrt(filled?.all ?? 0))), room: 64 }
}

/** Whether somebody is on it, or it moves some other way. @param {Task} task @param {number} asks */
export const awake = (task, asks) => ['work', 'review'].includes(tone(task, asks))

/** How many of its rows are done, none without a plan. @param {Task} task */
const part = ({ filled }) => (filled ? filled.done / filled.all : undefined)

/**
 * The task in one sentence, for a voice.
 * @param {Task} task
 * @param {number} asks
 */
export function spoken(task, asks) {
  const names = people(task)
  const share = part(task)
  const orbit = ORBITS.find(([one]) => one === task.orbit)?.[1]
  return [
    called(task),
    share === undefined ? 'no plan to count' : `${Math.floor(share * 100)} percent done`,
    orbit ? `on ${orbit}` : 'not placed yet',
    ...(names.length ? [`on it: ${names.map(nameOf).join(', ')}`] : []),
    ...(asks ? [`${asks} ${asks === 1 ? 'waits' : 'wait'} on you`] : []),
  ].join(', ')
}

/** The names that fit, each to point at, and how many more there are. @param {string[]} names */
const few = (names) => {
  const shown = names.length > 3 ? names.slice(0, 2) : names
  const words = shown.flatMap((name, i) => {
    const word = el('span', 'map-who', nameOf(name))
    word.dataset.member = name
    return i ? [', ', word] : [word]
  })
  return names.length > 3 ? [...words, ` and ${names.length - 2} more`] : words
}

/** @param {() => void} open */
export function planet(open) {
  const percent = el('b', '')
  const name = el('strong', '')
  const on = el('span', 'map-on')
  const sign = el('span', 'sign')
  const button = el('button', '', el('i', 'map-ball'), on, percent, name, sign)
  button.type = 'button'
  button.addEventListener('click', open)
  return {
    button,
    /**
     * @param {Task} task
     * @param {number} asks
     * @param {Place} place
     */
    update(task, asks, { x, y, radius }) {
      const names = people(task)
      const share = part(task)
      button.className = `map-planet ${tone(task, asks)}${quiet(task, asks) ? ' map-quiet' : ''}`
      button.style.setProperty('--x', `${x}px`)
      button.style.setProperty('--y', `${y}px`)
      button.style.setProperty('--size', `${2 * radius}px`)
      button.style.setProperty('--away', `${Math.round((Math.atan2(x, -y) * 180) / Math.PI)}deg`)
      button.style.setProperty('--lit', (share ?? 0).toFixed(3))
      percent.hidden = share === undefined
      percent.textContent = `${Math.floor((share ?? 0) * 100)}%`
      name.textContent = called(task)
      on.replaceChildren(...(names.length ? few(names) : [share === undefined ? 'no plan to count' : 'nobody on it']))
      sign.hidden = asks === 0
      sign.textContent = `${asks}`
      button.ariaLabel = spoken(task, asks)
    },
  }
}
