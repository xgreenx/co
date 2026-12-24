// What happened while the owner was away: what each task changed, those that wait on the owner first.

import { called, el, moment, style } from './dom.js'
import { ORBITS } from './orbits.js'
import { moment as asked, read } from './source.js'
import { waiting } from './waiting.js'

/** @import { Day, Happened, Missed, Parts } from './answers.js' */

// The style comes with the script.
await style('missed.css')

/** How many tasks stand open to read; the rest are a click away. */
const SHOWN = 12

/** How many answers one reading of the events takes at most. */
const MOST_READS = 5

/**
 * What happened since a moment; `next` is set where there is more.
 * @param {string} since
 * @param {AbortSignal} signal
 * @returns {Promise<Missed>}
 */
export async function happened(since, signal) {
  const until = new Date().toISOString()
  /** @type {Day} */
  let all = { events: [], titles: {}, unread: 0, next: asked(since) }
  for (let i = 0; i < MOST_READS && all.next; i++) {
    /** @type {Day} */
    const day = await read('page.day', signal, { since: all.next })
    all = { ...day, events: [...all.events, ...day.events], titles: { ...all.titles, ...day.titles } }
  }
  return { ...all, until }
}

/** @typedef {{ task: string, at: string, waits: boolean, fresh: boolean, merged: number, words: string[] }} Change */

/** @param {number} n @param {string} one */
const some = (n, one) => `${n} ${one}${n === 1 ? '' : 's'}`

/**
 * What each task changed, those that wait on the owner first, then the ones with the most merged, then the latest.
 * @param {Happened[]} events oldest first
 * @param {ReadonlySet<string | undefined>} asks the tasks that wait on the owner now
 * @returns {Change[]}
 */
export function changes(events, asks) {
  return [...Map.groupBy(events, (event) => event.task)]
    .map(([task, own]) => change(task, own, asks.has(task)))
    .sort((a, b) => +b.waits - +a.waits || b.merged - a.merged || Date.parse(b.at) - Date.parse(a.at))
}

/**
 * @param {string} task
 * @param {Happened[]} events its own, oldest first
 * @param {boolean} waits
 * @returns {Change}
 */
export function change(task, events, waits) {
  let fresh = false
  /** @type {string | undefined} */
  let orbit
  /** @type {string | null | undefined} */
  let step
  /** What became of each pull request, by its link. @type {Map<string, 'open' | 'merged' | 'closed'>} */
  const prs = new Map()
  for (const event of events) {
    if (event.kind === 'created') fresh = true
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
    step && (step === 'done' ? step : `at ${step.replaceAll('_', ' ')}`),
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
 * @param {() => string | undefined} since from when on it tells
 * @param {() => void} again reads it anew, up to now
 * @param {() => void} play plays it back on the map
 */
export function missed(place, open, since, again, play) {
  /** What stands there, so that an answer that changes none of it leaves an opened list open. @type {string | undefined} */
  let says

  /**
   * @param {Change} one
   * @param {string} title
   * @param {boolean} opens whether the task is open, and so has a card
   */
  function row({ task: id, at, waits, words }, title, opens) {
    const name = el(opens ? 'button' : 'strong', 'name', title)
    if (opens) name.addEventListener('click', () => open(id))
    return el('li', waits ? 'you' : '', name, el('small', 'quiet', moment(at)), el('small', '', words.join(', ')))
  }

  /** @param {string} words @param {() => void} press */
  function button(words, press) {
    const button = el('button', 'button', words)
    button.addEventListener('click', press)
    return button
  }
  const anew = () => button('Read again', again)

  return {
    /**
     * @param {Parts} parts
     */
    update({ missed, tasks, waits }) {
      const from = since()
      const going = new Map(tasks?.tasks.map((task) => [task.id, called(task)]))
      const all = changes(missed?.events ?? [], new Set(waiting(waits).map(({ task }) => task)))
      const rows = all.map((one) => ({
        one,
        title: missed?.titles[one.task] ?? going.get(one.task) ?? one.task,
        opens: going.has(one.task),
      }))
      const now = JSON.stringify([from, missed === undefined ? 'reading' : missed && { ...missed, events: [] }, rows])
      if (now === says) return
      says = now
      if (!from)
        return place.replaceChildren(
          el('p', 'none quiet', 'This is your first visit. Next time, what changed since stands here.'),
        )
      if (!missed) {
        const words = missed === null ? 'What changed has no answer now.' : 'Reading what changed…'
        return place.replaceChildren(el('p', 'none quiet', words), ...(missed === null ? [anew()] : []))
      }
      const lines = rows.map(({ one, title, opens }) => row(one, title, opens))
      const more = rows.length - SHOWN
      place.replaceChildren(
        el('h2', '', all.length ? sum(all) : 'Nothing changed'),
        el('p', 'quiet', `From ${moment(from)} to ${moment(missed.next ?? missed.until)}`),
        ...(all.length ? [button('Play it back', play)] : []),
        el('ul', '', ...lines.slice(0, SHOWN)),
        ...(more > 0
          ? [el('details', '', el('summary', '', `${some(more, 'more task')}`), el('ul', '', ...lines.slice(SHOWN)))]
          : []),
        ...(missed.next
          ? [el('p', 'quiet', `What came after ${moment(missed.next)} is left out: it is too much for one list.`)]
          : []),
        ...(missed.unread ? [el('p', 'quiet', `${some(missed.unread, 'task')} not read whole`)] : []),
        anew(),
      )
    },
  }
}
