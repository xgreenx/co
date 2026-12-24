// The card at a task: what it is for, what waits on the owner, who is on it.

import { called, day, el, moment, prLink } from './dom.js'
import { waiting, whole } from './waiting.js'

/** @import { Member, Parts, Row, Task } from './answers.js' */
/** @import { Wait } from './waiting.js' */

/** Who has a piece, or what it waits for. @param {Row} row */
const state = ({ owners, free_for, on_hold }) =>
  [...owners, ...(on_hold ? [`on hold: ${on_hold}`] : []), ...(free_for ? [`free for a ${free_for}`] : [])].join(', ') || 'nobody'

/** Who moves next on a pull request, in words. */
const MOVES = { author: 'its author goes on', reviewers: 'waits for its reviewers', merge: 'ready to merge' }

/** What a member does, in words. */
const STATES = {
  working: 'at work',
  idle: 'at rest',
  headless: 'wakes for messages',
  down: 'not running',
  off: 'held by its limits',
}

/**
 * @param {string} name
 * @param {Member | undefined} member
 */
function person(name, member) {
  const now = member ? `${STATES[member.state]}${member.since ? ` since ${moment(member.since)}` : ''}` : ''
  return el('li', '', el('span', '', name), el('span', 'quiet', now))
}

/**
 * One place presses the buttons, the list; the card leads there.
 * @param {Wait} wait
 */
function pressed({ key, stand }) {
  if (!stand) return undefined
  const link = el('a', 'button go', 'Its button is on the list')
  link.href = `#waits/${key}`
  return [el('p', '', link)]
}

/**
 * Fills the card with a task.
 * @param {HTMLElement} card
 * @param {Task} task
 * @param {Parts} all
 * @param {() => void} close
 */
export function fill(card, task, all, close) {
  const { waits, members } = all
  const title = el('h2', '', called(task))
  title.id = 'card-title'
  const button = el('button', 'button', 'Close')
  button.type = 'button'
  button.addEventListener('click', close)

  const asks = waiting(waits).filter((wait) => wait.task === task.id)
  const on = [...new Set(task.rows.flatMap((row) => row.owners))]
  /** @type {HTMLElement[]} */
  const parts = [el('div', 'head', title, button)]
  if (task.goal) parts.push(el('p', 'quiet', task.goal))
  if (task.paused) parts.push(el('p', '', `Paused since ${moment(task.paused)}: nothing new starts in it.`))
  if (!task.merges_without_owner) parts.push(el('p', '', 'Each of its requests waits for your yes.'))
  if (task.filled) {
    const { done, all } = task.filled
    const bar = el('div', 'bar', el('i', ''))
    bar.style.setProperty('--p', `${done / all}`)
    parts.push(bar, el('p', 'quiet', `${done} of ${all} pieces done`))
  }
  if (waits === null) parts.push(el('p', 'quiet', 'What waits on you has no answer now.'))
  asks.forEach((wait, i) => {
    const place = el('small', '', `Waits on you, ${i + 1} of ${asks.length}`)
    parts.push(el('section', 'ask', place, el('h3', 'what', wait.what), ...whole(wait, all, pressed(wait))))
  })
  if (task.decisions.length) {
    parts.push(
      el('h3', '', 'Your last decisions'),
      el('ul', '', ...task.decisions.map((d) => el('li', '', el('span', '', day(d.day)), el('span', '', d.text ?? `${d.id}, not shown here`)))),
    )
  }
  if (on.length) {
    const lines = on.map((name) => person(name, members?.members.find((member) => member.name === name)))
    parts.push(el('h3', '', 'On it'), el('ul', 'pieces', ...lines))
  }
  if (task.rows.length) {
    const lines = task.rows.map((row) => el('li', '', el('span', '', row.label ?? row.id ?? 'A piece not shown here'), el('span', 'quiet', state(row))))
    parts.push(el('h3', '', 'Open pieces'), el('ul', 'pieces', ...lines))
  }
  // Those on the owner stand above, in full.
  const others = task.blockers.filter(({ id }) => !asks.some((wait) => wait.key === `${task.id}-${id}`))
  if (others.length) {
    const lines = others.map(({ id, what, to }) => el('li', '', el('span', '', what ?? id ?? 'Not shown here'), el('span', 'quiet', to ? `waits for ${to}` : '')))
    parts.push(el('h3', '', 'What holds it up'), el('ul', 'pieces', ...lines))
  }
  if (task.prs.length) {
    const lines = task.prs.map((pr) => el('p', '', prLink(pr), el('span', 'quiet', ` ${MOVES[pr.move]}`)))
    parts.push(el('h3', '', 'Pull requests'), ...lines)
  }
  card.replaceChildren(...parts)
}
