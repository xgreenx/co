// What the members learned: each note, how it reaches a member and how often it did.

import { day, el, linked, style } from './dom.js'
import { nameOf } from './named.js'

/** @import { LiveNote, Parts, Trigger } from './answers.js' */

// The style comes with the script.
await style('notes.css')

/** The ways a note reaches a member, each with the notes that go it. @type {[string, (note: LiveNote) => boolean][]} */
const WAYS = [
  ['Came up when needed', ({ event, shown }) => !!event && shown.times > 0],
  ['Not needed yet', ({ event, shown }) => !!event && !shown.times],
  ['Found by asking', ({ event }) => !event],
]

/** What happens before a note comes up. @type {Record<Trigger['on'], string>} */
const EVENTS = {
  answer: 'a call answers',
  written: 'a file is written',
  created: 'a new file is written',
  message: 'a message comes',
  call: 'a call is made',
}

/** The choice of every place, and of the notes that name none. */
const ALL = 'All places'
const EVERYWHERE = 'Everywhere'

/** @param {number} n @param {string} one */
const many = (n, one) => `${n} ${one}${n === 1 ? '' : 's'}`

/** Words of which each is there in one of its forms. @param {string[][]} words */
const said = (words) => words.map((forms) => forms.map((form) => `\u201c${form}\u201d`).join(' or ')).join(' and ')

/** A text with what stands between backticks as code, and its addresses on GitHub as links. @param {string} text */
const worded = (text) =>
  text.split(/`([^`]+)`/).flatMap((part, i) => /** @type {(Node | string)[]} */ (i % 2 ? [el('code', '', part)] : linked(part)))

/** @param {Trigger} event */
function when({ on, words, lacks, command }) {
  return [
    `When ${EVENTS[on]}`,
    words.length ? ` with ${said(words)}` : '',
    lacks.length ? `, without ${said([lacks])}` : '',
    command.length ? `, to a command with ${said(command)}` : '',
  ].join('')
}

/** @param {LiveNote} note */
function count({ event, shown }) {
  if (!shown.times) return event ? 'never shown' : ''
  const last = shown.last ? `, last on ${day(shown.last)}` : ''
  return `shown ${many(shown.times, 'time')} to ${many(shown.members, 'member')}${last}`
}

/** @param {LiveNote} note */
function drawn(note) {
  const { id, text, by, since, repositories, roles, event, question, program } = note
  const how = [
    ...(event ? [when(event)] : []),
    ...(question ? [`Asked: ${question.question}`] : []),
    ...(program ? [`A program could do it: ${program}`] : []),
    `${by ? `Written by ${nameOf(by)}, stands` : 'Stands'} since ${day(since)}`,
  ]
  const facts = [repositories.join(', ') || EVERYWHERE, roles.map(nameOf).join(', ') || 'every role', count(note)]
  const item = el(
    'li',
    '',
    el('p', '', ...worded(text)),
    el('small', 'quiet', facts.filter(Boolean).join(' \u00b7 ')),
    el('details', '', el('summary', 'quiet', 'How it reaches them'), ...how.map((line) => el('p', '', ...worded(line)))),
  )
  item.id = `note-${id}`
  return item
}

/** The newest first. @param {LiveNote} a @param {LiveNote} b */
const newest = (a, b) => Date.parse(b.since) - Date.parse(a.since)

/** The notes of one way under their topics, the topic with the newest note first and those without one last. @param {LiveNote[]} notes */
function topics(notes) {
  const by = Map.groupBy(notes, ({ question }) => question?.topic ?? '')
  return [...by].sort(([a], [b]) => Number(!a) - Number(!b)).flatMap(([topic, its]) => [
    el('h3', '', topic || 'Other'),
    el('ul', '', ...its.map(drawn)),
  ])
}

/** @param {HTMLElement} place */
export function notes(place) {
  const said = el('h2', '')
  const missing = el('p', 'quiet')
  const choice = el('select', '')
  const label = el('label', 'quiet', 'Place ', choice)
  const body = el('div', '')
  place.append(said, missing, label, body)
  /** @type {LiveNote[]} */
  let all = []
  /** The place the reader chose. */
  let chosen = ALL
  /** Whether each part and note that the reader pressed is open. @type {Map<string, boolean>} */
  const held = new Map()
  /** @param {HTMLElement} one */
  const key = (one) => one.id || one.closest('li')?.id || ''

  function fill() {
    const at = choice.value
    const here = all.filter(({ repositories }) =>
      at === ALL ? true : at === EVERYWHERE ? !repositories.length : repositories.includes(at),
    )
    const ways = WAYS.flatMap(([title, goes], i) => {
      const its = here.filter(goes)
      if (!its.length) return []
      const way = el('details', 'way', el('summary', '', el('h2', '', `${title}: ${its.length}`)), ...topics(its))
      way.id = `way-${i}`
      return [way]
    })
    const fresh = el('div', '', ...ways)
    // What the reader opened or closed stays so; at first the notes that came up by themselves are open.
    for (const one of fresh.querySelectorAll('details')) {
      one.open = held.get(key(one)) ?? one.id === 'way-0'
    }
    // The same words stay as they are, and with them the focus.
    if (fresh.isEqualNode(body)) return
    const on = body.contains(document.activeElement) && document.activeElement?.closest('details')
    body.replaceChildren(...ways)
    const same = on && [...body.querySelectorAll('details')].find((one) => key(one) === key(on))
    if (same) same.querySelector('summary')?.focus({ preventScroll: true })
  }
  choice.addEventListener('change', () => {
    chosen = choice.value
    fill()
  })
  body.addEventListener('click', ({ target }) => {
    const one = target instanceof Element && target.closest('summary')?.parentElement
    // The browser opens or closes it after this.
    if (one instanceof HTMLDetailsElement) held.set(key(one), !one.open)
  })

  return {
    /** @param {Parts} parts */
    update({ notes }) {
      all = notes ? notes.notes.toSorted(newest) : []
      label.hidden = !all.length
      said.textContent = notes
        ? `${many(notes.notes.length, 'note')} the members can use`
        : notes === null
          ? 'The notes have no answer now.'
          : 'Reading the notes\u2026'
      missing.textContent = [
        ...(notes?.waiting ? [`${many(notes.waiting, 'more note')} still to be read by a second member.`] : []),
        ...(notes?.unread ? [`${many(notes.unread, 'line')} of the record can\u2019t be read.`] : []),
      ].join(' ')
      const places = [ALL, EVERYWHERE, ...new Set(all.flatMap(({ repositories }) => repositories).toSorted())]
      const at = places.includes(chosen) ? chosen : ALL
      // New options would change an open list under the reader's finger.
      if (places.join('\n') !== [...choice.options].map(({ value }) => value).join('\n')) {
        choice.replaceChildren(...places.map((name) => new Option(name)))
        choice.value = at
      }
      fill()
    },
  }
}
