// The orbits in words: each task and the orbit it is on. Another choice shows what would follow; nothing is saved.

import { called, el, style } from './dom.js'
import { after, firstTasks, ORBITS } from './orbits.js'
import { waiting } from './waiting.js'

/** @import { Orbit, Parts, Task } from './answers.js' */

// The style comes with the script.
await style('priorities.css')

/** The heading of the tasks that are on no orbit. */
const UNPLACED = 'Not placed yet'

/** @param {Orbit | null} orbit */
const named = (orbit) => ORBITS.find(([one]) => one === orbit)?.[1] ?? UNPLACED

/**
 * @param {HTMLElement} place
 * @param {(task: string) => void} open
 */
export function priorities(place, open) {
  /** @type {Parts} */
  let parts = {}
  /** The orbits tried, by task, the latest last. @type {Map<string, Orbit>} */
  const tried = new Map()
  /** @type {Map<string, ReturnType<typeof make>>} */
  const drawn = new Map()

  const orbits = [...ORBITS.map(([orbit]) => orbit), null].map((orbit) => {
    const count = el('span', 'quiet')
    const list = el('ul', '')
    const section = el('section', '', el('h2', '', `${named(orbit)} `, count), list)
    return { orbit, count, list, section }
  })
  const list = el('div', 'orbits', ...orbits.map(({ section }) => section))
  const said = el('div', '')
  said.ariaLive = 'polite'
  const undo = el('button', 'button', 'Undo')
  undo.type = 'button'
  undo.addEventListener('click', () => {
    tried.clear()
    draw()
  })
  const follows = el('aside', 'follows', said, undo)
  const note = el('p', 'none quiet')
  place.append(list, follows, note)

  /** @param {string} id */
  function make(id) {
    const name = el('button', 'name')
    name.type = 'button'
    name.addEventListener('click', () => open(id))
    const signs = el('small', 'quiet')
    const choice = el('select', '')
    const unplaced = el('option', '', UNPLACED)
    unplaced.value = ''
    choice.append(...ORBITS.map(([orbit, words]) => new Option(words, orbit)))
    choice.addEventListener('change', () => {
      const orbit = ORBITS.find(([one]) => one === choice.value)?.[0]
      const task = parts.tasks?.tasks.find((one) => one.id === id)
      tried.delete(id)
      if (orbit && orbit !== task?.orbit) tried.set(id, orbit)
      draw()
      // The row now stands in another list, which takes the focus from it.
      choice.focus({ preventScroll: true })
    })
    return { row: el('li', '', name, signs, choice), name, signs, choice, unplaced }
  }

  function draw() {
    const { tasks, waits } = parts
    const real = tasks?.tasks ?? []
    for (const [id, orbit] of tried) {
      const task = real.find((one) => one.id === id)
      if (!task || task.orbit === orbit) tried.delete(id)
    }
    const shown = after(real, tried)
    for (const [id, { row }] of drawn) {
      if (!shown.some((task) => task.id === id)) {
        row.remove()
        drawn.delete(id)
      }
    }
    for (const { orbit, count, list, section } of orbits) {
      const on = shown.filter((task) => task.orbit === orbit)
      section.hidden = !real.length || (!orbit && !on.length)
      count.textContent = `${on.length}`
      on.forEach((task, i) => {
        const made = drawn.get(task.id) ?? make(task.id)
        drawn.set(task.id, made)
        const { row, name, signs, choice, unplaced } = made
        const asks = waiting(waits).filter((wait) => wait.task === task.id).length
        const was = real.find((one) => one.id === task.id)?.orbit ?? null
        name.textContent = called(task)
        signs.textContent = [
          ...(tried.has(task.id) ? [`was: ${named(was)}`] : []),
          ...(asks ? [`${asks} ${asks === 1 ? 'waits' : 'wait'} on you`] : []),
          ...(task.rows.some(({ owners }) => owners.length) ? [] : ['nobody on it']),
        ].join(' · ')
        row.classList.toggle('moved', tried.has(task.id))
        // A task that was placed once can't become one that never was.
        if (was) unplaced.remove()
        else choice.prepend(unplaced)
        choice.value = task.orbit ?? ''
        choice.ariaLabel = `Orbit of ${called(task)}`
        if (list.children[i] !== row) list.insertBefore(row, list.children[i] ?? null)
      })
    }
    note.textContent = tasks
      ? real.length
        ? ''
        : 'No open task.'
      : tasks === null
        ? 'The tasks have no answer now.'
        : 'Reading the tasks…'
    follows.hidden = !real.length
    const words = real.length ? consequences(real, shown) : []
    // Words that stay the same are not spoken again.
    if (words.map((one) => one.textContent).join() !== [...said.children].map((one) => one.textContent).join())
      said.replaceChildren(...words)
    undo.hidden = !tried.size
    undo.textContent = tried.size > 1 ? 'Undo all' : 'Undo'
  }

  /**
   * @param {Task[]} real
   * @param {Task[]} shown
   */
  function consequences(real, shown) {
    const moved = shown.filter((task) => tried.has(task.id))
    if (!moved.length) {
      return [
        el('h3', '', 'Give a task another orbit'),
        el('p', 'quiet', 'Here you see who would switch. Nothing is saved.'),
      ]
    }
    const before = firstTasks(after(real, new Map()))
    const switches = [...firstTasks(shown)].filter(([member, first]) => before.get(member)?.id !== first.id)
    return [
      ...moved.map((task) => el('h3', '', `${called(task)} to ${named(task.orbit)}`)),
      el('h4', '', 'Would switch'),
      switches.length
        ? el('ul', '', ...switches.map(([member, first]) => el('li', '', `${member} to ${called(first)}`)))
        : el('p', '', 'Nobody: everyone keeps their first task.'),
      el('p', 'quiet', 'Reckoned from the open pieces of each member. Nothing is saved.'),
    ]
  }

  return {
    /** @param {Parts} next */
    update(next) {
      parts = next
      if (!parts.tasks) tried.clear()
      draw()
    },
  }
}
