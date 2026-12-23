// Where a button stands, in words, and all that is read before a press.

import { el, moment, onGitHub } from './dom.js'

/** @import { Press, Ready, Shown, Stand } from './answers.js' */

/** What a press at this stand would do. @param {Stand | null | undefined} stand @returns {Ready | null} */
export const next = (stand) => (stand?.is === 'ready' ? stand : stand?.is === 'failed' ? stand.next : null)

/** @param {unknown} one @param {unknown} other */
export const same = (one, other) => JSON.stringify(one) === JSON.stringify(other)

/** What a press says of `again` to a daemon that asks for it. @param {Shown} shown @returns {Pick<Press, 'again'>} */
export const agreed = ({ again }) => (again === undefined ? {} : { again: again !== null })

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
export const notes = ({ notes, again }) => [
  ...(again ? [el('p', 'changed', again)] : []),
  ...(notes.length ? [el('h4', '', 'Good to know'), lines(notes)] : []),
]

/** All of a press: every part, then what is good to know. @param {Shown} shown @param {Set<string>} [changed] */
export const parts = (shown, changed) => [facts(shown, changed), ...notes(shown)]

/** What became of a press, or why there is none. @param {Exclude<Stand, { is: 'ready' }>} stand */
export function said(stand) {
  switch (stand.is) {
    case 'unread':
      return [el('h4', '', 'Its button comes once GitHub says how it stands')]
    case 'stopped':
      return [el('h4', '', 'It can’t be pressed now'), lines(stand.why)]
    case 'listed':
      return [el('h4', '', 'Pressed with others'), el('p', '', 'It waits for its turn.')]
    case 'pressed':
      return [el('h4', '', `Pressed, ${moment(stand.at)}`), el('p', '', 'It runs.'), ...link(stand.link)]
    case 'done':
      return [el('h4', '', `Done, ${moment(stand.at)}`), ...link(stand.link)]
    case 'failed':
      return [el('h4', '', `Failed, ${moment(stand.at)}`), el('p', '', stand.why), ...link(stand.link)]
    case 'unanswered':
      return [
        el('h4', '', `Pressed, ${moment(stand.at)}, and nothing says what became of it`),
        ...onGitHub(stand.link, 'Look on GitHub'),
      ]
  }
}

/** What shows an act on GitHub. @param {string | null} address */
const link = (address) => (address ? onGitHub(address) : [])

/** @param {string[]} texts */
const lines = (texts) => el('ul', '', ...texts.map((text) => el('li', '', text)))
