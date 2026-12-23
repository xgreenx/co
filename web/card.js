// The card at a task: what it is for, what waits on the owner, who is on it.

import { day, el, prLink } from './dom.js'

/** @import { Member, Parts, Task, Wait } from './answers.js' */

/** Who moves next on a pull request, in words. */
const MOVES = { author: 'its author goes on', reviewers: 'under review', merge: 'ready to merge' }

/**
 * @param {Wait} wait
 * @param {string} place
 */
function ask(wait, place) {
  return el(
    'section',
    'ask',
    el('small', '', place),
    el('h4', '', wait.what),
    ...(wait.why ? [el('p', 'quiet', wait.why)] : []),
    el('p', '', `We advise: ${wait.recommend}`),
    ...(wait.link ? [el('p', '', prLink(wait.link))] : []),
  )
}

/**
 * @param {string} name
 * @param {Task} task
 * @param {Member | undefined} member
 */
function person(name, task, member) {
  const said = member?.said?.task === task.id ? member.said.text : ''
  return el(
    'li',
    'work',
    el('b', '', name),
    el('span', '', said),
    el('span', 'quiet', !member ? '' : member.working ? 'now' : 'at rest'),
  )
}

/**
 * Fills the card with a task.
 * @param {HTMLElement} card
 * @param {Task} task
 * @param {Parts} parts
 * @param {() => void} close
 */
export function fill(card, task, { waits, members }, close) {
  const title = el('h2', '', task.title)
  title.id = 'card-title'
  const button = el('button', 'button', 'Close')
  button.type = 'button'
  button.addEventListener('click', close)

  const waiting = waits?.items.filter((wait) => wait.task === task.id) ?? []
  const on = [...new Set(task.rows.flatMap((row) => row.owners))]
  /** @type {HTMLElement[]} */
  const parts = [el('div', 'head', title, button)]
  if (task.goal) parts.push(el('p', 'quiet', task.goal))
  if (task.filled) {
    const { done, all } = task.filled
    const bar = el('div', 'bar', el('i', ''))
    bar.style.setProperty('--p', `${all ? done / all : 0}`)
    parts.push(bar, el('p', 'quiet', `${done} of ${all} pieces done`))
  }
  if (waits === null) parts.push(el('p', 'quiet', 'What waits on you has no answer now.'))
  waiting.forEach((wait, i) => parts.push(ask(wait, `Waits on you, ${i + 1} of ${waiting.length}`)))
  if (task.decisions.length) {
    parts.push(
      el('h3', '', 'Your last decisions'),
      el('ul', '', ...task.decisions.map((d) => el('li', '', el('span', '', day(d.at)), el('span', '', d.text)))),
    )
  }
  if (on.length) {
    const lines = on.map((name) => person(name, task, members?.find((member) => member.name === name)))
    parts.push(el('h3', '', 'On it, and what each did last'), el('ul', '', ...lines))
  }
  if (task.prs.length) {
    const lines = task.prs.map((pr) => el('p', '', prLink(pr), el('span', 'quiet', ` ${MOVES[pr.move]}`)))
    parts.push(el('h3', '', 'Pull requests'), ...lines)
  }
  card.replaceChildren(...parts)
}
