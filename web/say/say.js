// The forms the owner speaks with, each beside what it is about.

import { called, el } from '../dom.js'
import { form } from './form.js'
import { stamp } from './words.js'

/** @import { Orbit, Parts, RoleSetup, Task } from '../answers.js' */
/** @import { Wait } from '../waiting.js' */

/** How far an item may be put off. */
const FURTHEST_DAYS = 30
/** The hour at which one comes back unless another is picked. */
const MORNING = 9
/** @type {[Orbit, string][]} */
const ORBITS = [['now', 'Now'], ['next', 'Next'], ['later', 'Later']]

/** @param {string} words @param {() => void} press */
function button(words, press) {
  const made = el('button', 'button', words)
  made.type = 'button'
  made.addEventListener('click', press)
  return made
}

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
export function forms(...way) {
  const open = form(...way)
  /** What was typed and not sent, until the page is loaded again. @type {Map<string, string>} */
  const drafts = new Map()

  /** @param {string} key @param {string} words @param {string} [first] */
  function text(key, words, first) {
    const field = el('textarea', '')
    field.rows = 4
    field.value = first ?? drafts.get(key) ?? ''
    field.addEventListener('input', () => drafts.set(key, field.value))
    return { label: labelled(words, field), value: () => field.value.trim(), sent: () => void drafts.delete(key) }
  }

  /** @param {number} item @param {string} mark @param {Wait} wait @param {string} [first] */
  function answer(item, mark, { what }, first) {
    const { label, value, sent } = text(`answer ${item}`, 'Your answer', first)
    const make = () => (value() ? /** @type {const} */ ({ says: 'answer', item, mark, text: value() }) : null)
    open({ title: what, fields: [label], make, waits: true, said: sent })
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

  return {
    /** The forms about the whole company. */
    company: () => [
      button('New task', () => {
        const { label, value, sent } = text('task', 'What it is about')
        open({ title: 'A new task', fields: [label], make: () => (value() ? { says: 'task', text: value() } : null), said: sent })
      }),
      button('Stop all work', () =>
        open({ title: 'Stop everything?', note: 'At once, for everybody. The manager lets it go on again, on your word.', make: () => ({ says: 'stop' }) }),
      ),
    ],
    /** The forms at one that waits; none for one that is off the list. @param {Wait} wait */
    wait(wait) {
      const { n, mark, details } = wait
      if (n === undefined || !mark) return []
      const choices = details?.choices.map(({ say }) => button(`Answer: ${say}`, () => answer(n, mark, wait, say))) ?? []
      const own = button(choices.length ? 'Another answer' : 'Answer', () => answer(n, mark, wait))
      return [el('div', 'buttons says', ...choices, own, button('Later', () => later(n, wait)))]
    },
    /** The forms at a role. @param {RoleSetup} role */
    role({ id, title, members }) {
      /** @param {boolean} more */
      const staff = (more) => () => open({ title, note: 'The manager does it.', make: () => ({ says: 'staff', role: id, more }) })
      return el('div', 'buttons says', button('One more', staff(true)), ...(members.length ? [button('One fewer', staff(false))] : []))
    },
    /** The forms at a task. @param {Task} task @param {Parts} parts */
    task(task, { members }) {
      const names = members?.members.map(({ name }) => name) ?? []
      const on = new Set(task.rows.flatMap(({ owners }) => owners))
      const near = [...names.filter((name) => on.has(name)), ...names.filter((name) => !on.has(name))]
      const free = names.filter((name) => !on.has(name))
      const moves = ORBITS.filter(([orbit]) => orbit !== task.orbit).map(([to, words]) =>
        button(`Move to ${words}`, () => open({ title: called(task), make: () => ({ says: 'orbit', task: task.id, to }) })),
      )
      const people = [
        ...(near.length ? [button('Write to a member', () => line(near))] : []),
        ...(free.length ? [button('Put somebody on it', () => assign(task, free))] : []),
      ]
      return el('div', 'buttons says', ...moves, ...people)
    },
  }
}
