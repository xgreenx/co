// The queue of test runs: which one goes, which ones wait and for whom, and how the last ones ended, each with its bar
// on one line of time.

import { called, clock, el, moment } from './dom.js'
import { nameOf } from './named.js'
import { sigil } from './sigils.js'

/** @import { Parts, TestRun } from './answers.js' */

const MINUTE = 60_000
/** The least that the line of time shows. */
const SHOWN_MS = 30 * MINUTE
/** The most: an older run's bar begins at the edge. */
const MOST_MS = 3 * 60 * MINUTE
/** How often the bars grow while somebody looks. */
const GROWS_MS = 20_000

/** @param {number} ms */
function lasted(ms) {
  const minutes = Math.floor(ms / MINUTE)
  if (minutes < 1) return 'under a minute'
  return minutes < 60 ? `${minutes} min` : `${Math.floor(minutes / 60)} h ${minutes % 60} min`
}

/** @param {string | null | undefined} at @param {number} other */
const ms = (at, other) => (at ? Date.parse(at) : other)

/** @param {number} n @param {string} one @param {string} many */
const count = (n, one, many) => `${n === 0 ? 'no' : n} ${n === 1 ? one : many}`

/** Which of three a run stands among. @param {TestRun} run */
const stand = ({ started, ended }) => (ended ? 'ended' : started ? 'goes' : 'waits')

/** What an end is called, and the sign and the colour of its bar. */
const ENDS = {
  passed: { says: 'Passed', sign: '✓' },
  failed: { says: 'Failed', sign: '✕' },
  answered: { says: 'Answered by GitHub before its turn', sign: '↗' },
  not_run: { says: 'Did not run', sign: '–' },
}

/** @param {HTMLElement} place @param {(task: string) => void} open */
export function runs(place, open) {
  /** @type {Parts} */
  let parts = {}
  /** @type {ReturnType<typeof setTimeout> | undefined} */
  let grows

  /** @param {TestRun} run */
  function who({ owner }) {
    const role = parts.members?.members.find(({ name }) => name === owner)?.role
    return el('span', 'who', sigil(parts.look?.sigils[role ?? ''], 22) ?? '', el('strong', '', nameOf(owner)))
  }

  /** @param {TestRun} run */
  function forWhat({ task }) {
    if (!task) return []
    const known = parts.tasks?.tasks.find(({ id }) => id === task)
    if (!known) return [task]
    const link = el('button', 'link', called(known))
    link.type = 'button'
    link.addEventListener('click', () => open(task))
    return [link]
  }

  /** @param {TestRun} run @param {TestRun[]} waiting @param {number} now */
  function says(run, waiting, now) {
    const added = ms(run.added, now)
    if (run.ended && run.end) {
      const took = run.started ? ` ${run.end === 'passed' ? 'in' : 'after'} ${lasted(ms(run.ended, now) - ms(run.started, now))}` : ''
      return `${ENDS[run.end].says}${took}, ${moment(run.ended)}`
    }
    if (run.started) return `runs for ${lasted(now - ms(run.started, now))}`
    const place = waiting.indexOf(run)
    return `${place ? `number ${place + 1}` : 'next'}, waits ${lasted(now - added)}`
  }

  /** @param {TestRun} run @param {TestRun[]} waiting @param {number} from @param {number} now */
  function line(run, waiting, from, now) {
    const at = (/** @type {number} */ when) => `${((Math.max(when, from) - from) / (now - from)) * 100}%`
    const [added, ended] = [ms(run.added, now), ms(run.ended, now)]
    const began = ms(run.started, ended)
    const bar = el('div', 'bar', el('span', 'waited'), ...(run.started ? [el('span', 'ran')] : []))
    bar.style.setProperty('--added', at(added))
    bar.style.setProperty('--began', at(began))
    bar.style.setProperty('--ended', at(ended))
    bar.setAttribute('aria-hidden', 'true')
    const sign = run.end ? el('span', 'how', ENDS[run.end].sign) : ''
    if (sign) sign.setAttribute('aria-hidden', 'true')
    const row = el('li', `run-${run.end ?? stand(run)}`,
      el('p', 'head', who(run), el('span', 'stands', sign, says(run, waiting, now))),
      el('p', 'quiet', el('code', '', run.command), ` in ${run.repo ?? 'no repository'}`, ...forWhat(run).flatMap((one) => [' · ', one])),
      ...(run.front ? [el('p', 'why', `Goes first: ${run.front}`)] : []),
      ...(run.why ? [el('p', 'why', run.why)] : []),
      bar,
    )
    return row
  }

  /** The clock over the bars. @param {number} from @param {number} now */
  function axis(from, now) {
    const step = now - from > 90 * MINUTE ? 60 * MINUTE : now - from > 45 * MINUTE ? 30 * MINUTE : 10 * MINUTE
    const ticks = []
    for (let when = Math.ceil(from / step) * step; when < now - step / 3; when += step) {
      const tick = el('span', '', clock(new Date(when)))
      tick.style.setProperty('--at', `${((when - from) / (now - from)) * 100}%`)
      ticks.push(tick)
    }
    const made = el('div', 'axis', ...ticks, el('span', 'now', 'now'))
    made.setAttribute('aria-hidden', 'true')
    return made
  }

  function drawn() {
    if (parts.runs === undefined) return [el('p', 'none quiet', 'Reading the test runs…')]
    if (!parts.runs) return [el('p', 'none quiet', 'The queue has no answer now.')]
    const all = parts.runs.runs
    const now = Date.now()
    const of = (/** @type {string} */ which) => all.filter((run) => stand(run) === which)
    const [goes, waits, ended] = [of('goes'), of('waits'), of('ended')]
    const oldest = Math.min(now - SHOWN_MS, ...all.map(({ added }) => ms(added, now)))
    const from = Math.max(oldest, now - MOST_MS)
    /** @param {string} head @param {TestRun[]} list */
    const group = (head, list) =>
      list.length ? [el('h3', '', head), el('ol', '', ...list.map((run) => line(run, waits, from, now)))] : []
    const longest = Math.max(...waits.map(({ added }) => now - ms(added, now)))
    const title = goes.length || waits.length
      ? `${count(goes.length, 'test run goes', 'test runs go')}, ${count(waits.length, 'waits', 'wait')}`
      : 'No test run goes'
    return [
      el('h2', '', title[0]?.toUpperCase() + title.slice(1)),
      ...(waits.length ? [el('p', 'quiet', `The longest wait so far: ${lasted(longest)}.`)] : []),
      ...(all.length ? [axis(from, now)] : [el('p', 'quiet', 'The next one shows here as soon as somebody asks for it.')]),
      ...group('Goes now', goes),
      ...group('Waits', waits),
      ...group('Ended', ended),
    ]
  }

  function draw() {
    clearTimeout(grows)
    if (place.hidden || document.hidden) return
    place.replaceChildren(...drawn())
    if (parts.runs?.runs.some(({ ended }) => !ended)) grows = setTimeout(draw, GROWS_MS)
  }
  document.addEventListener('visibilitychange', draw)

  return {
    /** @param {Parts} now */
    update(now) {
      parts = now
      draw()
    },
  }
}
