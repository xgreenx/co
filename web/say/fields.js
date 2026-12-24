// The fields of each form the owner speaks with, loaded when the first one is opened.

import { called, el } from '../dom.js'
import { form } from './form.js'
import { stamp } from './words.js'

/** @import { Task, Word } from '../answers.js' */
/** @import { Wait } from '../waiting.js' */

/** How far an item may be put off. */
const FURTHEST_DAYS = 30
/** The hour at which one comes back unless another is picked. */
const MORNING = 9

/** @param {string} words @param {HTMLElement} field */
const labelled = (words, field) => el('label', '', el('span', 'quiet', words), field)

/** @param {string} words @param {[value: string, words: string][]} all */
function pick(words, all) {
  const field = el('select', '')
  field.append(
    ...all.map(([value, words]) => {
      const one = el('option', '', words)
      one.value = value
      return one
    }),
  )
  return { field, label: labelled(words, field) }
}

/** The value of a date and time field. @param {Date} at */
const field = (at) => stamp(at).slice(0, 16)

/** @param {Parameters<typeof form>} way */
export function fields(...way) {
  const open = form(...way)
  /** What was typed and not sent, until the page is loaded again. @type {Map<string, string>} */
  const drafts = new Map()

  /** @param {string} key @param {string} words */
  function text(key, words) {
    const field = el('textarea', '')
    field.rows = 4
    field.value = drafts.get(key) ?? ''
    field.addEventListener('input', () => drafts.set(key, field.value))
    return { label: labelled(words, field), value: () => field.value.trim(), sent: () => void drafts.delete(key) }
  }

  /**
   * An answer: `ready` as it is, or one to type.
   * @param {number} item @param {string} mark @param {Wait} wait
   * @param {(text: string) => void} given @param {boolean} brief @param {string} [ready]
   */
  function answer(item, mark, { what }, given, brief, ready) {
    /** @param {string} text @returns {Word} */
    const says = (text) => ({ says: 'answer', item, mark, text })
    if (ready) return open({ title: what, make: () => says(ready), waits: true, brief, said: () => given(ready) })
    const { label, value, sent } = text(`answer ${item}`, 'Your answer')
    const said = () => {
      const text = value()
      sent()
      given(text)
    }
    open({ title: what, fields: [label], make: () => (value() ? says(value()) : null), waits: true, brief, said })
  }

  /** @param {number} item @param {Wait} wait */
  function later(item, wait) {
    const at = el('input', '')
    at.type = 'datetime-local'
    const back = new Date()
    back.setDate(back.getDate() + 1)
    back.setHours(MORNING, 0, 0, 0)
    const last = new Date()
    last.setDate(last.getDate() + FURTHEST_DAYS)
    at.value = field(back)
    at.min = field(new Date())
    at.max = field(last)
    const make = () =>
      at.value && at.validity.valid ? /** @type {const} */ ({ says: 'later', item, until: stamp(new Date(at.value)) }) : null
    const by = wait.details?.by
    const note = `${by ? `An answer helps: ${by}. ` : ''}It leaves the list until then, ${FURTHEST_DAYS} days at most.`
    open({ title: 'Later', note, fields: [labelled('It comes back at', at)], make, waits: true })
  }

  /** @param {string[]} names */
  function line(names) {
    const { field, label } = pick('To', names.map((name) => [name, name]))
    const { label: typed, value, sent } = text('line', 'Your line')
    const make = () => (value() ? /** @type {const} */ ({ says: 'line', to: field.value, text: value() }) : null)
    open({ title: 'Write to a member', note: 'The manager gets a copy.', fields: [label, typed], make, said: sent })
  }

  /** @param {Task} task @param {string[]} names */
  function assign(task, names) {
    const { field, label } = pick('Who', names.map((name) => [name, name]))
    open({ title: `Somebody for ${called(task)}`, fields: [label], make: () => ({ says: 'assign', member: field.value, task: task.id }) })
  }

  function task() {
    const { label, value, sent } = text('task', 'What it is about')
    open({ title: 'A new task', fields: [label], make: () => (value() ? { says: 'task', text: value() } : null), said: sent })
  }

  return { open, answer, later, line, assign, task }
}
