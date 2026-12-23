// What happened while the owner was away, played back on the map: beat after beat, each with its words.

import { el, moment } from './dom.js'
import { acts } from './life.js'
import { change } from './missed.js'

/** @import { Act, Happened, Missed, Shape } from './answers.js' */

/** The whole of it takes no longer, seconds, however much happened. */
const WHOLE = 40
/** A beat's words can be read in the shortest, and nothing is gained after the longest, seconds. */
const SHORTEST = 1.25
const LONGEST = 3

/** @typedef {{ task: string, at: string, words: string[], acts: Act[] }} Beat what one task did without another between */

/**
 * The beats of an absence in their order, and how long each stands, seconds. Of more than `whole` has room for, those
 * that changed the most stay.
 * @param {Happened[]} events oldest first
 * @returns {{ beats: Beat[], seconds: number, left: number }} left: how many beats are left out
 */
export function schedule(events, whole = WHOLE) {
  /** @type {Happened[][]} */
  const runs = []
  for (const event of events) {
    const last = runs.at(-1)
    if (last?.[0].task === event.task) last.push(event)
    else runs.push([event])
  }
  const all = runs.map((run) => ({ run, told: change(run[0].task, run, false) }))
  /** @param {typeof all[number]} one */
  const weight = ({ run, told }) => told.merged * 4 + +told.fresh * 4 + +(told.words[0] !== 'worked on') * 2 + Math.min(1, run.length / 10)
  const room = Math.max(1, Math.floor(whole / SHORTEST))
  const kept = new Set(all.toSorted((a, b) => weight(b) - weight(a)).slice(0, room))
  const beats = all
    .filter((one) => kept.has(one))
    .map(({ run, told: { task, at, words } }) => ({ task, at, words, acts: acts(run, []) }))
  return { beats, seconds: Math.min(LONGEST, whole / Math.max(1, beats.length)), left: all.length - beats.length }
}

/**
 * Plays an absence back over the shape, until its end or until `signal` ends it.
 * @param {HTMLElement} place where the shape stands
 * @param {() => Shape} shape the one that stands there now
 * @param {Missed} missed
 * @param {(task: string) => string} called
 * @param {(task: string) => Promise<void> | undefined} look opens a task's card, until it is closed; none for an ended task
 * @param {AbortSignal} signal
 */
export async function playback(place, shape, missed, called, look, signal) {
  const { beats, seconds, left } = schedule(missed.events)
  const off = new AbortController()
  const until = AbortSignal.any([off.signal, signal])
  const when = el('small', 'quiet', '')
  const title = el('strong', '', '')
  const what = el('span', '', '')
  const told = el('button', 'beat', when, title, what)
  const stop = el('button', 'button', 'Stop')
  const bar = el('i', '')
  const panel = el('div', 'playback', told, stop, bar)
  /** @type {string | undefined} */
  let task
  /** Ends as the card closes, which the playback waits for. @type {Promise<void> | undefined} */
  let held
  stop.addEventListener('click', () => off.abort())
  told.addEventListener('click', () => {
    held = task === undefined ? undefined : look(task)
  })
  place.after(panel)
  try {
    for (const [i, beat] of beats.entries()) {
      task = beat.task
      when.textContent = `${i + 1} of ${beats.length} · ${moment(beat.at)}`
      title.textContent = called(task)
      what.textContent = beat.words.join(', ')
      bar.style.width = `${((i + 1) / beats.length) * 100}%`
      shape().tell?.(beat)
      await rest(seconds, until)
      await held
      held = undefined
    }
    task = undefined
    shape().tell?.()
    when.textContent = 'Now'
    title.textContent = 'That was all'
    what.textContent = left ? `${left} smaller ${left === 1 ? 'change' : 'changes'} left out` : ''
    await rest(LONGEST, until)
  } catch (why) {
    if (!until.aborted) throw why
  } finally {
    shape().tell?.()
    panel.remove()
  }
}

/** @param {number} seconds @param {AbortSignal} signal @returns {Promise<void>} */
const rest = (seconds, signal) =>
  new Promise((done, stopped) => {
    signal.throwIfAborted()
    const timer = setTimeout(done, seconds * 1000)
    signal.addEventListener('abort', () => (clearTimeout(timer), stopped(signal.reason)), { once: true })
  })
