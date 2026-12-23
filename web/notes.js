// What the members learned: each note, how it reaches a member and how often it did.

import { day, el, linked } from './dom.js'

/** @import { LiveNote, Parts, Trigger } from './answers.js' */

/** The ways a note reaches a member, each with the notes that go it. @type {[string, (note: LiveNote) => boolean][]} */
const WAYS = [
  ['Shown by itself', ({ event, shown }) => !!event && shown.times > 0],
  ['Never shown by itself yet', ({ event, shown }) => !!event && !shown.times],
  ['Found by a question', ({ event }) => !event],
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
    `${by ? `Written by ${by}, stands` : 'Stands'} since ${day(since)}`,
  ]
  const facts = [repositories.join(', ') || EVERYWHERE, roles.join(', ') || 'every role', count(note)]
  const item = el(
    'li',
    '',
    el('p', '', ...linked(text)),
    el('small', 'quiet', facts.filter(Boolean).join(' \u00b7 ')),
    el('details', '', el('summary', 'quiet', 'How it reaches them'), ...how.map((line) => el('p', '', ...linked(line)))),
  )
  item.id = `note-${id}`
  return item
}

/** The newest first. @param {LiveNote} a @param {LiveNote} b */
const newest = (a, b) => Date.parse(b.since) - Date.parse(a.since)

/** The notes of one way under their topics, the topic with the newest note first. @param {LiveNote[]} notes */
function topics(notes) {
  const by = Map.groupBy(notes, ({ question }) => question?.topic ?? '')
  return [...by].flatMap(([topic, its]) => [
    el('h3', '', topic || 'No topic'),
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

  function fill() {
    const at = choice.value
    const here = all.filter(({ repositories }) =>
      at === ALL ? true : at === EVERYWHERE ? !repositories.length : repositories.includes(at),
    )
    const open = new Set([...body.querySelectorAll('details[open]')].map((one) => one.closest('li')?.id))
    const fresh = WAYS.flatMap(([title, goes]) => {
      const its = here.filter(goes)
      return its.length ? [el('section', '', el('h2', '', `${title}: ${its.length}`), ...topics(its))] : []
    })
    for (const item of fresh.flatMap((part) => [...part.querySelectorAll('li')])) {
      if (open.has(item.id)) item.querySelector('details')?.setAttribute('open', '')
    }
    // The same words stay as they are, and with them the focus.
    if (!el('div', '', ...fresh).isEqualNode(body)) body.replaceChildren(...fresh)
  }
  choice.addEventListener('change', fill)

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
      const at = places.includes(choice.value) ? choice.value : ALL
      choice.replaceChildren(...places.map((name) => new Option(name)))
      choice.value = at
      fill()
    },
  }
}
