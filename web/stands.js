// Where a button stands, in words, and all that is read before a press.

import { el, linked, moment, onGitHub } from './dom.js'
import { nameOf } from './named.js'

/** @import { Ready, Shown, Stand } from './answers.js' */

/** What a press at this stand would do. @param {Stand | null | undefined} stand @returns {Ready | null} */
export const next = (stand) => (stand?.is === 'ready' ? stand : stand?.is === 'failed' ? stand.next : null)

/** @param {unknown} one @param {unknown} other */
export const same = (one, other) => JSON.stringify(one) === JSON.stringify(other)

/**
 * Every part of what a press does.
 * @param {Shown} shown
 * @param {Set<string>} [changed] the names of the parts to mark
 */
export const facts = ({ facts }, changed) =>
  el(
    'dl',
    '',
    ...facts.flatMap(({ name, text }) => [el('dt', changed?.has(name) ? 'changed' : '', name), el('dd', '', text)]),
  )

/** What is good to know before a press. @param {Shown} shown */
export const notes = ({ notes }) => [
  ...(notes.length ? [el('h4', '', 'Good to know'), lines(notes)] : []),
]

/** All of a press: every part, then what is good to know. @param {Shown} shown @param {Set<string>} [changed] */
export const parts = (shown, changed) => [facts(shown, changed), ...notes(shown)]

/** What became of a press, or why there is none. @param {Exclude<Stand, { is: 'ready' }>} stand */
export function said(stand) {
  switch (stand.is) {
    case 'stopped':
      return [el('h4', '', 'It can’t be pressed now'), lines(stand.why)]
    case 'held':
      return [
        grey('On hold'),
        ...stand.by.map(({ part, by, since, reason }) =>
          el(
            'div',
            '',
            el('h4', '', ...linked(`${nameOf(by)} holds ${part ? `${part}, which it joins,` : 'it'} since ${moment(since)}`)),
            ...reason.map((text) => el('p', '', text)),
          ),
        ),
        ...(stand.why.length ? [el('h4', '', 'This stops it too'), lines(stand.why)] : []),
        ...(stand.failed ? failure('Its last press failed', stand.failed) : []),
      ]
    case 'conflict':
      return [grey(`Conflict, ${nameOf(stand.by)} is fixing it`), ...(stand.why.length ? [lines(stand.why)] : []), ...(stand.failed ? failure('Its last press failed', stand.failed) : [])]
    case 'listed':
      return [el('h4', '', 'Pressed with others'), el('p', '', 'It waits for its turn.')]
    case 'pressed':
      return [el('h4', '', `Pressed, ${moment(stand.at)}`), el('p', '', 'It runs.'), ...link(stand.link)]
    case 'done':
      return [el('h4', '', `Done, ${moment(stand.at)}`), ...link(stand.link)]
    case 'failed':
      return failure('Failed', stand)
    case 'unanswered':
      return [
        el('h4', '', `Pressed, ${moment(stand.at)}, and nothing says what became of it`),
        ...onGitHub(stand.link, 'Look on GitHub'),
      ]
  }
}

/**
 * When and why a press failed, and where to look.
 * @param {string} head
 * @param {{ at: string, why: string, link: string | null }} press
 */
const failure = (head, { at, why, link: page }) => [el('h4', '', `${head}, ${moment(at)}`), el('p', '', why), ...link(page)]

/** The button of a merge that waits for a member, in the place of the one that can be pressed. @param {string} words */
function grey(words) {
  const button = el('button', 'button', words)
  button.type = 'button'
  button.disabled = true
  return el('div', 'buttons', button)
}

/** What shows an act on GitHub. @param {string | null} address */
const link = (address) => (address ? onGitHub(address) : [])

/** @param {string[]} texts */
const lines = (texts) => el('ul', '', ...texts.map((text) => el('li', '', text)))

/**
 * Why a press was refused, with an item's words for the number that the daemon knows it by.
 * @param {string} refused
 * @param {(n: number) => string} what
 */
export const refusal = (refused, what) =>
  `Nothing was pressed: ${refused.replace(/\.$/, '').replace(/\bitem (\d+)\b/g, (_, n) => `“${what(Number(n))}”`)}.`
