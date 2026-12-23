// What happened while the owner was away: what each task changed, those that wait on the owner first.

import { called, el, moment } from '../../dom.js'
import { ORBITS } from '../../orbits.js'
import { read, moment as asked } from '../../source.js'

/** @import { Day, Happened, Parts, Tasks } from '../../answers.js' */

/** How many tasks stand open to read; the rest are a click away. */
const SHOWN = 12

/** How many answers one reading of the events takes at most. */
const MOST_READS = 5

/**
 * What happened since a moment; `next` is set where there is more.
 * @param {string} since
 * @param {AbortSignal} signal
 * @returns {Promise<Day>}
 */
export async function happened(since, signal) {
  /** @type {Day} */
  let all = { events: [], unread: 0, next: asked(since) }
  for (let i = 0; i < MOST_READS && all.next; i++) {
    /** @type {Day} */
    const day = await read(`page.day?${new URLSearchParams({ since: all.next })}`, signal)
    all = { ...day, events: [...all.events, ...day.events] }
  }
  return all
}

/** @typedef {{ task: string, at: string, waits: boolean, fresh: boolean, merged: number, words: string[] }} Change */

/** @param {number} n @param {string} one */
const some = (n, one) => `${n} ${one}${n === 1 ? '' : 's'}`

/**
 * What each task changed, those that wait on the owner first, then the ones with the most merged, then the latest.
 * @param {Happened[]} events oldest first
 * @returns {Change[]}
 */
export function changes(events) {
  return [...Map.groupBy(events, (event) => event.task)]
    .map(([task, own]) => change(task, own))
    .sort((a, b) => +b.waits - +a.waits || b.merged - a.merged || Date.parse(b.at) - Date.parse(a.at))
}

/**
 * @param {string} task
 * @param {Happened[]} events its own, oldest first
 * @returns {Change}
 */
function change(task, events) {
  let waits = false
  let fresh = false
  /** @type {string | undefined} */
  let orbit
  /** @type {string | null | undefined} */
  let step
  /** What became of each pull request, by its link. @type {Map<string, 'open' | 'merged' | 'closed'>} */
  const prs = new Map()
  for (const event of events) {
    if (event.kind === 'created') fresh = true
    else if (event.kind === 'blocked') waits ||= event.to === 'owner'
    else if (event.kind === 'resolved') waits = false
    else if (event.kind === 'moved') orbit = ORBITS.find(([one]) => one === event.to)?.[1]
    else if (event.kind === 'stepped') step = event.step
    else if (event.kind === 'linked') prs.set(event.pr, 'open')
    else if (event.kind === 'settled') prs.set(event.pr, event.state)
  }
  const count = (/** @type {string} */ state) => [...prs.values()].filter((one) => one === state).length
  const [merged, open, closed] = ['merged', 'open', 'closed'].map(count)
  const words = [
    waits && 'waits on you',
    fresh && 'new',
    merged && `${some(merged, 'pull request')} merged`,
    open && `${open} opened`,
    closed && `${closed} closed without a merge`,
    orbit && `now on ${orbit}`,
    step && `at ${step.replaceAll('_', ' ')}`,
  ].filter((one) => typeof one === 'string')
  return { task, at: events[events.length - 1].at, waits, fresh, merged, words: words.length ? words : ['worked on'] }
}

/** @param {Change[]} all */
function sum(all) {
  const merged = all.reduce((n, one) => n + one.merged, 0)
  const fresh = all.filter((one) => one.fresh).length
  return [
    `${some(all.length, 'task')} changed`,
    ...(merged ? [`${some(merged, 'pull request')} merged`] : []),
    ...(fresh ? [`${some(fresh, 'new task')}`] : []),
  ].join(', ')
}

/**
 * @param {HTMLElement} place
 * @param {(task: string) => void} open
 */
export function missed(place, open) {
  /**
   * @param {Change} one
   * @param {Tasks | null | undefined} tasks
   */
  function row({ task: id, at, waits, words }, tasks) {
    const task = tasks?.tasks.find((one) => one.id === id)
    const name = el(task ? 'button' : 'strong', 'name', task ? called(task) : id)
    if (task) name.addEventListener('click', () => open(id))
    return el('li', waits ? 'you' : '', name, el('small', 'quiet', moment(at)), el('small', '', words.join(', ')))
  }

  return {
    /**
     * @param {Parts} parts
     * @param {string | undefined} since when the owner was last here
     */
    update({ missed, tasks }, since) {
      if (!since) return place.replaceChildren(el('p', 'none quiet', 'This is your first visit. Next time, what changed since stands here.'))
      if (!missed) {
        const words = missed === null ? 'What changed has no answer now.' : 'Reading what changed…'
        return place.replaceChildren(el('p', 'none quiet', words))
      }
      const all = changes(missed.events)
      const rows = all.map((one) => row(one, tasks))
      const more = rows.length - SHOWN
      place.replaceChildren(
        el('h2', '', all.length ? sum(all) : 'Nothing changed'),
        el('p', 'quiet', `Since you were here: ${moment(since)}`),
        el('ul', '', ...rows.slice(0, SHOWN)),
        ...(more > 0 ? [el('details', '', el('summary', '', `${some(more, 'more task')}`), el('ul', '', ...rows.slice(SHOWN)))] : []),
        ...(missed.next ? [el('p', 'quiet', `What came after ${moment(missed.next)} is left out: it is too much for one list.`)] : []),
      )
    },
  }
}
