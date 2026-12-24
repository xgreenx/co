// What the owner wished for, and how far each wish is.

import { called, el, prLink, style } from './dom.js'

/** @import { Parts, Task, Wish } from './answers.js' */

// The style comes with the script.
await style('wishes.css')

/** The states in the heading's order: what the owner can act on, then the way of a wish. The list may say others. */
const STATES = ['with you', 'wished', 'planned', 'in work', 'built', 'live', 'done', 'dropped']

/** The state's own word: the detail stands behind it. @param {Wish} wish */
const word = ({ state }) => state.split(':')[0]

/** How many wishes stand where. @param {Wish[]} wishes */
function sum(wishes) {
  const words = wishes.map(word)
  return [
    ...STATES.map((state) => ({ state, count: words.filter((one) => one === state).length })),
    { state: 'in other words', count: words.filter((one) => !STATES.includes(one)).length },
  ]
    .filter(({ count }) => count)
    .map(({ state, count }) => `${count} ${state}`)
    .join(', ')
}

/** Where the list and the rows of the plans say different things. @param {Wish} wish */
function differs({ state, written }) {
  if (written === null) return []
  return written === state ? ['Every row is done, and nobody has called it live yet.'] : [`The list says: ${written}.`]
}

/**
 * @param {Wish} wish
 * @param {Task[]} tasks
 */
function line(wish, tasks) {
  const { number, what, said, state, rows, lost, prs } = wish
  const kept = rows.filter((row) => row.state !== 'dropped')
  const done = kept.filter((row) => row.state === 'done').length
  const task = (/** @type {string} */ id) => called(tasks.find((one) => one.id === id) ?? { id, title: null })
  const words = [
    ...(what ? [what] : []),
    ...(kept.length ? [`${done} of ${kept.length} ${kept.length === 1 ? 'row' : 'rows'} done.`] : []),
    ...differs(wish),
    ...lost.map((one) => `No plan has its row ${one.row} of ${task(one.task)}.`),
  ]
  const chip = el('span', `state ${word(wish).replaceAll(' ', '-')}`, state)
  return el(
    'li',
    '',
    chip,
    el('strong', '', `${number === null ? '' : `${number}. `}${wish.wish}`),
    ...(said ? [el('span', 'quiet', ` ${said}`)] : []),
    ...(words.length ? [el('p', 'quiet', words.join(' '))] : []),
    ...(prs.length ? [el('p', '', ...prs.flatMap((pr, i) => (i ? [', ', prLink(pr)] : [prLink(pr)])))] : []),
  )
}

/** @param {HTMLElement} place */
export function wishes(place) {
  /** @param {...HTMLElement} drawn */
  function draw(...drawn) {
    const fresh = el('div', '', ...drawn)
    const now = el('div', '', ...[...place.childNodes].map((node) => node.cloneNode(true)))
    // The same words stay as they are, and with them the focus on a link.
    if (!fresh.isEqualNode(now)) place.replaceChildren(...fresh.childNodes)
  }

  return {
    /** @param {Parts} parts */
    update({ wishes, tasks }) {
      if (!wishes) {
        const words = wishes === null ? 'Your wishes have no answer now.' : 'Reading your wishes…'
        return draw(el('p', 'none quiet', words))
      }
      const { wishes: all, unread } = wishes
      const late = unread
        ? [el('p', 'late', `${unread} ${unread === 1 ? 'plan' : 'plans'} can’t be read: those wishes stand as the list has them.`)]
        : []
      if (!all.length) return draw(...late, el('p', 'none quiet', 'No wish is on the list.'))
      const sections = [...new Set(all.map(({ section }) => section))]
      draw(
        el('h2', '', sum(all)),
        ...late,
        ...sections.flatMap((section) => [
          ...(section === null ? [] : [el('h3', '', section)]),
          el('ul', '', ...all.filter((wish) => wish.section === section).map((wish) => line(wish, tasks?.tasks ?? []))),
        ]),
      )
    },
  }
}
