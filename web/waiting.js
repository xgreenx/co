// What waits on the owner: his list and the blockers to him, as one list.

import { called, day, el, ending, linked, moment } from './dom.js'
import { nameOf } from './named.js'

/** @import { Details, Ended, Hold, Item, Owned, Parts, Stand, Task, Waits } from './answers.js' */

/** @typedef {{ key: string, n?: number, by: string | null, what: string, recommend: string | null, since: string, task?: string, link?: string, mark?: string | null, details?: Details, stand?: Stand | null, answered?: Item['answered'], question?: boolean }} Wait */

/**
 * What waits on him, without what he answered.
 * @param {Waits | null | undefined} waits
 */
export const waiting = (waits) => listed(waits).filter(({ answered }) => !answered)

/**
 * All of his list, answered or not.
 * @param {Waits | null | undefined} waits
 * @returns {Wait[]}
 */
export function listed(waits) {
  if (!waits) return []
  return [
    ...waits.items.map((item) => ({ ...item, key: `${item.n}`, task: item.details?.task })),
    ...waits.blockers.map(({ blocker, ...rest }) => ({ ...rest, key: `${blocker.task}-${blocker.id}`, task: blocker.task })),
  ]
}

/** What may wait besides, in words: what is not shown, and what can't be read. @param {Waits | null | undefined} waits */
export function missing(waits) {
  const { hidden = 0, unread = 0 } = waits ?? {}
  return [
    ...(hidden ? [`${hidden} more ${hidden === 1 ? 'waits' : 'wait'} whose words are not shown here.`] : []),
    ...(unread ? [`${unread} ${unread === 1 ? 'task' : 'tasks'} can’t be read, so more may wait.`] : []),
  ]
}

/**
 * @param {Hold} hold
 * @param {Task[]} tasks
 */
function held(hold, tasks) {
  if ('member' in hold) return nameOf(hold.member)
  if ('wait' in hold) return `another question here, number ${hold.wait}`
  const task = tasks.find((one) => one.id === hold.row.task)
  return task ? called(task) : hold.row.task
}

/**
 * @param {string} title
 * @param {...(Node | string)} children
 */
const part = (title, ...children) => el('section', '', el('h4', '', title), ...children)

/** What he answered and when, as the list has it. @param {Wait} wait */
export const answer = ({ answered }) =>
  answered ? [el('p', '', `You answered at ${moment(answered.at)}${answered.words ? `: “${answered.words}”` : '.'}`)] : []

/** @param {string} text */
const line = (text) => el('p', '', ...linked(text))

/** What an answer ends, as the end of a sentence. @param {Ended} ends */
const ended = (ends) => (ends === 'earlier' ? 'an earlier decision.' : `${ends.decision.id}: ${ends.decision.settles}`)

/** All that ends with an answer, as sentences, the first as the end of one. @param {Ended} ends */
export const over = (ends) => [
  ended(ends),
  ...(ends !== 'earlier' && ends.decision.keeps ? [`${ends.decision.id} then no longer keeps this for you: ${ends.decision.keeps}`] : []),
]

/** Why it is the owner's to decide, as a sentence. @param {Owned} his */
export function owned(his) {
  if (his === 'earlier') return 'An earlier decision keeps this for you.'
  if ('act' in his) return `This is yours to do: ${his.act}`
  return 'topic' in his ? `You decide on ${his.topic}.` : `${his.decision.id} keeps this for you: ${his.decision.keeps}`
}

/**
 * All that is known about one, in full: nothing the owner decides on is shortened.
 * @param {Wait} wait
 * @param {Parts} parts
 * @param {HTMLElement[]} [ends] what ends it here; without it, the way to GitHub
 */
export function whole({ by: asker, recommend, link, since, details }, { tasks }, ends = link ? ending(link) : []) {
  const advice = recommend === null ? 'Nobody advises an answer' : `We advise: ${recommend}`
  const asked = `Asked ${asker ? `by ${nameOf(asker)} ` : ''}on ${day(since)}`
  if (!details) {
    return [part(advice), ...ends, el('p', 'quiet', `${asked}, without more details.`)]
  }
  const { step, why, act, because, choices, takes, by, undo, holds, his } = details
  return [
    el('p', 'quiet', step),
    ...(his ? [part('Why you', line(owned(his)))] : []),
    part('What happened', line(why)),
    part(`What to do: ${takes}`, el('ol', '', ...act.map((one) => el('li', '', ...linked(one))))),
    ...ends,
    part(advice, line(because)),
    ...choices.map(({ say, then, ends }) => part(`With \u201c${say}\u201d`, line(then), ...(ends ? over(ends).map((text, at) => line(at ? text : `This ends ${text}`)) : []))),
    ...(holds?.length ? [part('What stands still', line(`${[...new Set(holds.map((hold) => held(hold, tasks?.tasks ?? [])))].join(', ')}.`))] : []),
    part('To take it back', line(undo)),
    el('p', 'quiet', `${asked}${by ? `. An answer helps: ${by}` : ''}`),
  ]
}
