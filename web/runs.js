// The test runs on one line of time: GitHub's checks of the open requests, then this Mac's queue, and how the last ones
// ended.

import { called, clock, el, moment, prLink, swap } from './dom.js'
import { nameOf } from './named.js'
import { sigil } from './sigils.js'

/** @import { Parts, QueuedRun, TestCheck, TestedRequest, TestRuns } from './answers.js' */
/** @typedef {{ from: number, now: number }} Span */

const MINUTE = 60_000
/** The least that the line of time shows. */
const SHOWN_MS = 30 * MINUTE
/** How often it asks again, and the bars grow, while somebody looks. */
const AGAIN_MS = 20_000
/** A read of GitHub that is no older counts as now. */
const FRESH_MS = MINUTE
/** How many of those that ended stand open. */
const NEWEST = 5

/** @param {number} ms */
function lasted(ms) {
  const minutes = Math.floor(ms / MINUTE)
  if (minutes < 1) return 'under a minute'
  return minutes < 60 ? `${minutes} min` : `${Math.floor(minutes / 60)} h ${minutes % 60} min`
}

/** What an end is called, and its sign. */
const ENDS = {
  passed: { says: 'Passed', sign: '✓' },
  failed: { says: 'Failed', sign: '✕' },
  answered: { says: 'GitHub had the answer', sign: '↗' },
  not_run: { says: 'Didn’t run', sign: '–' },
}

/** @param {keyof typeof ENDS} how @param {number | undefined} took none where it never ran @param {string} at */
function ended(how, took, at) {
  const { says, sign } = ENDS[how]
  const mark = el('span', 'how', sign)
  mark.setAttribute('aria-hidden', 'true')
  const long = took === undefined ? '' : ` ${how === 'failed' ? 'after' : 'in'} ${lasted(took)}`
  return el('span', 'ends', mark, `${says}${long}, ${moment(at)}`)
}

/** @param {TestCheck} check */
const isOpen = ({ stands }) => stands === 'waits' || stands === 'runs'

/** Whether something of it still goes that a merge waits for. @param {TestedRequest} request */
const goes = ({ checks, through }) => !through && checks.some(isOpen)

/** @param {TestedRequest} request */
const named = ({ pr, title }) => el('strong', '', prLink(pr, title ?? undefined))

/** The checks that stand `how`, in one line. @param {TestedRequest} request @param {'passed' | 'failed'} how */
function already({ checks }, how) {
  const names = checks.filter(({ stands }) => stands === how).map(({ name }) => name ?? 'a check')
  return names.length ? [el('p', how === 'failed' ? 'fell' : 'quiet', `${ENDS[how].says}: ${names.join(', ')}`)] : []
}

/** How a check stands and for how long, as far as GitHub was asked. @param {TestCheck} check @param {string} read @param {number} now */
function standing({ stands, since }, read, now) {
  const asked = Date.parse(read)
  const long = (/** @type {number} */ until) => (since ? ` ${lasted(Math.max(0, until - Date.parse(since)))}` : '')
  if (now - asked < FRESH_MS) return `${stands}${long(now)}`
  return `${stands}${long(asked)}, read ${clock(new Date(asked))}`
}

/** What waited since `added`, ran since `began` and is known until `known`. @param {Span} span @param {number} added @param {number} began @param {number} known */
function bar({ from, now }, added, began, known) {
  const at = (/** @type {number} */ when) => `${((Math.min(Math.max(when, from), now) - from) / (now - from)) * 100}%`
  const made = el(
    'div',
    'time',
    ...(began > added ? [el('span', 'waited')] : []),
    ...(began < known ? [el('span', 'ran')] : []),
  )
  made.style.setProperty('--added', at(added))
  made.style.setProperty('--began', at(began))
  made.style.setProperty('--known', at(known))
  made.setAttribute('aria-hidden', 'true')
  return made
}

/** The clock over the bars. @param {Span} span */
function axis({ from, now }) {
  const shown = now - from
  const step = shown > 90 * MINUTE ? 60 * MINUTE : shown > 45 * MINUTE ? 30 * MINUTE : 10 * MINUTE
  const ticks = []
  for (let when = Math.ceil(from / step) * step; when < now - step / 3; when += step) {
    const tick = el('span', '', clock(new Date(when)))
    tick.style.setProperty('--at', `${((when - from) / shown) * 100}%`)
    ticks.push(tick)
  }
  const made = el('div', 'axis', ...ticks, el('span', 'now', 'now'))
  made.setAttribute('aria-hidden', 'true')
  return made
}

/** A request with a bar for each check that goes, those that run first. @param {TestedRequest} request @param {HTMLElement} whose @param {Span} span */
function tested(request, whose, span) {
  const read = Date.parse(request.read)
  const known = span.now - read < FRESH_MS ? span.now : read
  const running = request.checks.filter(({ stands }) => stands === 'runs')
  const waiting = request.checks.filter(({ stands }) => stands === 'waits')
  const lines = [...running, ...waiting].flatMap((check) => {
    const says = el('span', check.stands, standing(check, request.read, span.now))
    const head = el('p', 'pair', el('span', '', check.name ?? 'A check'), says)
    if (!check.since) return [head]
    const since = Date.parse(check.since)
    return [head, bar(span, since, check.stands === 'runs' ? since : known, known)]
  })
  return el(
    'li',
    running.length ? 'run-goes' : '',
    el('p', '', named(request)),
    whose,
    ...lines,
    ...already(request, 'failed'),
    ...already(request, 'passed'),
  )
}

/** A request whose merge waits for none of the checks that go. @param {TestedRequest} request @param {number} now */
function aside(request, now) {
  const open = request.checks.filter(isOpen)
  const says = open.map((check) => `${check.name ?? 'A check'} ${standing(check, request.read, now)}`)
  return el('li', 'quiet', named(request), el('span', 'ends', says.join(', ')))
}

/** The end of a request whose checks all ended. @param {TestedRequest} request */
function through(request) {
  const { checks } = request
  const newest = checks.flatMap(({ ended }) => ended ?? []).toSorted((a, b) => Date.parse(b) - Date.parse(a))[0]
  if (!newest || checks.some(isOpen)) return []
  const starts = checks.flatMap(({ since }) => (since ? [Date.parse(since)] : []))
  const took = starts.length ? Date.parse(newest) - Math.min(...starts) : undefined
  const how = checks.some(({ stands }) => stands === 'failed') ? 'failed' : 'passed'
  return [{ at: newest, line: el('li', `run-${how}`, named(request), ended(how, took, newest)) }]
}

/**
 * @param {HTMLElement} place
 * @param {(task: string) => void} open
 * @param {() => void} again asks for a newer answer
 */
export function runs(place, open, again) {
  const body = el('div', '')
  place.append(body)
  /** @type {Parts} */
  let parts = {}
  /** @type {ReturnType<typeof setTimeout> | undefined} */
  let next
  /** Whether the older ends are open. */
  let earlier = false

  /** @param {{ owner: string | null }} run */
  function who({ owner }) {
    if (!owner) return el('strong', '', 'A member')
    const role = parts.members?.members.find(({ name }) => name === owner)?.role
    return el('span', 'who', sigil(parts.look?.sigils[role ?? ''], 22) ?? '', el('strong', '', nameOf(owner)))
  }

  /** A button that opens the task `id`; none where the page doesn't know it. @param {string | null | undefined} id */
  function task(id) {
    const known = parts.tasks?.tasks.find((task) => task.id === id)
    if (!known) return []
    const link = el('button', 'link', called(known))
    link.type = 'button'
    link.addEventListener('click', () => open(known.id))
    return [' · ', link]
  }

  /** Who opened a request, and for what. @param {TestedRequest} request */
  const whose = (request) => el('p', 'quiet', ...(request.owner ? [who(request)] : []), ...task(request.task))

  /** What a run is for. @param {QueuedRun} run */
  function work({ what }) {
    if (!what) return el('span', 'quiet', 'for a task that is kept off this page')
    const does = what.command ? el('code', '', what.command) : what.holds ? 'holds the queue' : 'a command kept off this page'
    return el('span', 'quiet', does, what.repo ? ` in ${what.repo}` : '', ...task(what.task))
  }

  /** A run of the queue that goes, or waits behind `ahead` others. @param {QueuedRun} run @param {number} ahead @param {Span} span */
  function queued(run, ahead, span) {
    const added = Date.parse(run.added)
    const began = run.started ? Date.parse(run.started) : span.now
    const says = run.started
      ? el('span', 'runs', `runs ${lasted(span.now - began)}`)
      : el('span', 'waits', `${ahead ? `number ${ahead + 1}` : 'next'}, waits ${lasted(span.now - added)}`)
    const front = run.what?.front
    return el(
      'li',
      run.started ? 'run-goes' : '',
      el('p', 'pair', who(run), says),
      el('p', '', work(run)),
      ...(front ? [el('p', '', `Goes first: ${front}`)] : []),
      bar(span, added, began, span.now),
    )
  }

  /** The end of a run of the queue. @param {QueuedRun} run */
  function over(run) {
    if (!run.ended) return []
    const { at, how } = run.ended
    const ran = run.started && (how === 'passed' || how === 'failed')
    const took = ran ? Date.parse(at) - Date.parse(run.started ?? at) : undefined
    return [{ at, line: el('li', `run-${how}`, el('span', '', who(run), ' ', work(run)), ended(how, took, at)) }]
  }

  /** One line for each that ended, the newest first. @param {HTMLElement[]} lines */
  function ends(lines) {
    if (!lines.length) return []
    const list = (/** @type {HTMLElement[]} */ some) => el('ol', 'ended', ...some)
    const first = [el('h3', '', 'Ended'), list(lines.slice(0, NEWEST))]
    if (lines.length <= NEWEST) return first
    const rest = el('details', '', el('summary', '', 'Earlier'), list(lines.slice(NEWEST)))
    rest.open = earlier
    rest.addEventListener('toggle', () => (earlier = rest.open))
    return [...first, rest]
  }

  /** @param {TestRuns} runs */
  function drawn({ since, requests, here }) {
    const now = Date.now()
    const queue = (here ?? []).filter(({ ended }) => !ended)
    const run = queue.filter(({ started }) => started)
    // One with a word on why it goes first is ahead of the others.
    const wait = queue
      .filter(({ started }) => !started)
      .toSorted((a, b) => Number(!a.what?.front) - Number(!b.what?.front) || a.id - b.id)
    const open = requests.filter(goes)
    const busy = open.filter(({ checks }) => checks.some(({ stands }) => stands === 'runs')).length
    const [going, waiting] = [run.length + busy, wait.length + open.length - busy]
    const starts = [
      ...open.flatMap(({ checks }) => checks.filter(isOpen).flatMap(({ since }) => since ?? [])),
      ...queue.map(({ added }) => added),
    ].map((at) => Date.parse(at))
    const span = { from: Math.max(Date.parse(since), Math.min(now - SHOWN_MS, ...starts)), now }
    const said = going ? `${going} test ${going === 1 ? 'run is' : 'runs are'} going` : 'No test is running'
    const lines = [...requests.flatMap(through), ...(here ?? []).flatMap(over)]
    const free = requests.filter((one) => one.through && one.checks.some(isOpen))
    return [
      el('h2', '', waiting ? `${said}, ${waiting} ${waiting === 1 ? 'waits' : 'wait'}` : said),
      ...(starts.length ? [axis(span)] : []),
      ...(open.length ? [el('h3', '', 'On GitHub'), el('ol', '', ...open.map((one) => tested(one, whose(one), span)))] : []),
      ...(queue.length
        ? [
            el('h3', '', 'On this Mac'),
            el('ol', '', ...run.map((one) => queued(one, 0, span)), ...wait.map((one, n) => queued(one, n, span))),
          ]
        : []),
      ...(here ? [] : [el('p', 'quiet', 'This Mac’s own queue has no answer now.')]),
      ...ends(lines.toSorted((a, b) => Date.parse(b.at) - Date.parse(a.at)).map(({ line }) => line)),
      ...(free.length
        ? [el('h3', '', 'Holds nothing up'), el('ol', 'ended', ...free.map((one) => aside(one, now)))]
        : []),
    ]
  }

  function says() {
    if (parts.runs) return drawn(parts.runs)
    const none = parts.runs === undefined ? 'Reading the test runs…' : 'The test runs have no answer now.'
    return [el('p', 'none quiet', none)]
  }

  function draw() {
    clearTimeout(next)
    if (place.hidden || document.hidden) return
    swap(body, el('div', '', ...says()))
    next = setTimeout(() => {
      again()
      draw()
    }, AGAIN_MS)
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
