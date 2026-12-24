// A task's deployments on its card: the steps of the one that goes on, how long each took and what is left.

import { clock, el, moment, onGitHub } from './dom.js'
import { held } from './held.js'
import { deploys as ask } from './source.js'
import { svg } from './svg.js'

/** @import { Deploy, DeployStep } from './answers.js' */

/** How often the time that is left is counted anew, ms. */
export const COUNTS = 10_000
const MINUTE = 60_000
/** With more steps than this the tile names the one that goes on alone. */
const NAMED = 5

/** So long, in words. @param {number} ms */
export function lasted(ms) {
  const minutes = Math.round(ms / MINUTE)
  if (ms < MINUTE) return `${Math.max(1, Math.round(ms / 1000))} s`
  if (minutes < 60) return `${minutes} min`
  const hours = Math.floor(minutes / 60)
  if (hours >= 48) return `${Math.floor(hours / 24)} days`
  return `${hours} h${minutes % 60 ? ` ${minutes % 60} min` : ''}`
}

/** What is said of one that ended, and its sign. @param {string} how */
function end(how) {
  switch (how) {
    case 'success':
    case 'neutral':
      return { word: 'Done', sign: 'done' }
    case 'skipped':
      return { word: 'Left out', sign: 'next' }
    case 'cancelled':
      return { word: 'Stopped', sign: 'broke' }
    default:
      return { word: 'Failed', sign: 'broke' }
  }
}

/** What a step says of its time; nothing where nobody can tell. @param {DeployStep} step */
function time({ stands, started, ended, ends }) {
  if (stands.kind === 'waits') return 'waits for a yes'
  if (stands.kind === 'ended') {
    const { word, sign } = end(stands.how)
    if (sign === 'next') return word.toLowerCase()
    const took = started && ended ? lasted(Date.parse(ended) - Date.parse(started)) : ''
    return sign === 'done' ? took : [word.toLowerCase(), took && `after ${took}`].filter(Boolean).join(' ')
  }
  const left = ends ? Date.parse(ends) - Date.now() : 0
  return left > 0 ? `about ${lasted(Math.max(left, MINUTE))} left` : ''
}

/** Its sign: `done`, `broke`, `goes` or `next`. @param {DeployStep | undefined} step */
const sign = (step) => {
  const { stands } = step ?? {}
  if (stands?.kind === 'ended') return end(stands.how).sign
  return stands?.kind === 'goes' || stands?.kind === 'waits' ? 'goes' : 'next'
}

const DRAWN = { done: 'M5 12.500l4.500 4.500L19 7.500', broke: 'M7 7l10 10M17 7L7 17' }

/** @param {DeployStep | undefined} step none for one that is still to come */
function entry(step) {
  const how = sign(step)
  const drawn = how === 'done' || how === 'broke' ? [svg('svg', { viewBox: '0 0 24 24', 'aria-hidden': 'true' }, svg('path', { d: DRAWN[how] }))] : []
  return el('li', how, el('i', '', ...drawn), el('b', '', step ? (step.name ?? 'Not shown here') : 'to come'), el('small', '', step ? time(step) : ''))
}

/** Its steps, and a place for each that is still to come. @param {Deploy} deploy */
function road({ steps, of }) {
  const many = Math.max(steps.length, of ?? 0) > NAMED
  const all = el('ol', many ? 'road many' : 'road', ...steps.map(entry))
  for (let n = steps.length; n < (of ?? 0); n++) all.append(entry(undefined))
  return all
}

/** @param {Deploy} deploy */
const goes = ({ stands }) => stands.kind !== 'ended'

/** Which step it is on, and when all of it should be done. @param {Deploy} deploy */
function place({ steps, of, ends }) {
  const step = of && steps.length && steps.length <= of ? [`Step ${steps.length} of ${of}`] : []
  const at = ends && Date.parse(ends) > Date.now() ? [`about ${clock(new Date(ends))}`] : []
  return [...step, ...at].join(', ')
}

/** One on the page of the tile. @param {Deploy} deploy */
function whole(deploy) {
  const { name, run, started, stands } = deploy
  const said = stands.kind === 'ended'
    ? `${end(stands.how).word}, ${moment(stands.at)}`
    : [`Started ${moment(started)}`, place(deploy)].filter(Boolean).join('. ')
  return el('section', 'deploy', el('h4', '', name), el('p', 'quiet', said), ...(goes(deploy) ? [road(deploy)] : []), ...onGitHub(run))
}

/** @param {() => void} draw runs when an answer came, or the time that is left has changed */
export function deployments(draw) {
  /** @type {Deploy[]} */
  let all = []
  /** @type {ReturnType<typeof setInterval> | undefined} */
  let counts
  /** Whether the last ask for them got no answer. */
  let lost = false

  const reads = held(ask, ({ deploys }) => {
    all = deploys
    clearInterval(counts)
    counts = all.some(goes) ? setInterval(draw, COUNTS) : undefined
    lost = false
    draw()
  }, () => {
    lost = true
    draw()
  })

  function forget() {
    clearInterval(counts)
    counts = undefined
    all = []
    lost = false
  }

  return {
    /** @param {string} task */
    show(task) {
      if (reads.show(task)) forget()
    },
    again: reads.again,
    clear() {
      reads.clear()
      forget()
    },
    /** The one that goes on, as its tile shows it. */
    now() {
      const deploy = all.find(goes)
      if (!deploy) return
      const step = deploy.steps.findLast(({ stands }) => stands.kind !== 'queued')
      const { stands } = deploy
      return {
        waits: stands.kind === 'waits',
        title: (stands.kind === 'waits' ? stands.step : step?.name) ?? deploy.name,
        name: deploy.name,
        place: place(deploy),
        road: road(deploy),
      }
    },
    /** All of them, for the page of the tile. */
    all: () => (lost && !all.length ? [el('p', 'quiet', 'The deployments have no answer now.')] : all.map(whole)),
  }
}
