// The orbits in words: each task and the orbit it is on. Another choice moves the task at once and shows what follows.

import { called, el } from './dom.js'
import { nameOf } from './named.js'
import { after, firstTasks, ORBITS } from './orbits.js'
import { waiting } from './waiting.js'

/** @import { Orbit, Parts, Task, Word } from './answers.js' */
/** @import { Went } from './say/sending.js' */

/** The heading of the tasks that are on no orbit. */
const UNPLACED = 'Not placed yet'

/** @param {Orbit | null} orbit */
const named = (orbit) => ORBITS.find(([one]) => one === orbit)?.[1] ?? UNPLACED

/**
 * A move and how far it is. `said`: the word that it was written down as, none for one that can't be undone.
 * @typedef {{
 *   id: string, name: string, from: Orbit | null, to: Orbit | null, switches: [string, Task][],
 *   is: 'going' | 'said' | 'refused' | 'lost', why?: string, said?: string, again?: () => Promise<Went>,
 * }} Move
 */

/**
 * @param {HTMLElement} place
 * @param {(task: string) => void} open
 * @param {(word: Word, files: []) => Promise<Went>} send
 */
export function priorities(place, open, send) {
  /** @type {Parts} */
  let parts = {}
  /** The orbits of the tasks he moved, until the answers have them, the latest last. @type {Map<string, Orbit | null>} */
  const moved = new Map()
  /** The moves that were written down, or may have been, since the tasks were last read. @type {Set<Move>} */
  const written = new Set()
  /** The latest move. @type {Move | undefined} */
  let last
  /** One word goes after the other, so the latest choice is the one that stands. @type {Promise<void>} */
  let line = Promise.resolve()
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
    const move = last
    if (move?.again) return go(move, move.again)
    if (!move?.said) return
    const { id, name, from, to, said: word } = move
    start(id, name, to, from, { says: 'undo', word })
  })

  /**
   * Shows the task on its new orbit and sends the word that puts it there.
   * @param {string} id @param {string} name @param {Orbit | null} from @param {Orbit | null} to @param {Word} word
   */
  function start(id, name, from, to, word) {
    // The next move takes the button that sends an unanswered one again, so that task goes back to where the answers have it.
    if (last?.is === 'lost') moved.delete(last.id)
    const real = parts.tasks?.tasks ?? []
    const before = firstTasks(after(real, moved))
    moved.delete(id)
    moved.set(id, to)
    const switches = [...firstTasks(after(real, moved))].filter(([member, first]) => before.get(member)?.id !== first.id)
    go({ id, name, from, to, switches, is: 'going' }, () => send(word, []))
  }

  /** @param {Move} move @param {() => Promise<Went>} sends */
  function go(move, sends) {
    last = move
    move.is = 'going'
    move.again = undefined
    draw()
    line = line.then(sends).then((went) => {
      if ('refused' in went) {
        Object.assign(move, { is: 'refused', why: went.refused })
        // A later choice for the same task stands.
        if (moved.get(move.id) === move.to) moved.delete(move.id)
      } else if ('said' in went) {
        Object.assign(move, { is: 'said', said: went.said.undoable ? went.said.id : undefined })
        written.add(move)
      } else {
        Object.assign(move, { is: 'lost', again: went.again })
        // It may have been written down all the same: the next answers say it.
        written.add(move)
      }
      // What went wrong is told, also once he has moved another task.
      if (move.is !== 'said' && last?.id !== move.id) last = move
      draw()
    })
  }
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
      const from = moved.get(id) ?? task?.orbit ?? null
      if (task && orbit && orbit !== from) start(id, called(task), from, orbit, { says: 'orbit', task: id, to: orbit })
      // The row now stands in another list, which takes the focus from it.
      choice.focus({ preventScroll: true })
    })
    return { row: el('li', '', name, signs, choice), name, signs, choice, unplaced }
  }

  function draw() {
    const { tasks, waits } = parts
    const real = tasks?.tasks ?? []
    const shown = after(real, moved)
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
        const was = real.find((one) => one.id === task.id)?.orbit
        name.textContent = called(task)
        signs.textContent = [
          ...(asks ? [`${asks} ${asks === 1 ? 'waits' : 'wait'} on you`] : []),
          ...(task.rows.some(({ owners }) => owners.length) ? [] : ['nobody on it']),
        ].join(' · ')
        row.classList.toggle('moved', last?.id === task.id && last.is !== 'refused')
        // A task that was placed once can't become one that never was.
        if (was || task.orbit) unplaced.remove()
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
    // Before the first move it only says what one can do here.
    follows.classList.toggle('calm', !last)
    const words = real.length ? consequences() : []
    // Words that stay the same are not spoken again.
    if (words.map((one) => one.textContent).join() !== [...said.children].map((one) => one.textContent).join())
      said.replaceChildren(...words)
    undo.hidden = !last?.said && !last?.again
    undo.disabled = last?.is === 'going'
    undo.textContent = last?.again ? 'Send it again' : 'Undo'
  }

  /** Who has another first task now; folded where the note lies over the list. @param {Move['switches']} switches */
  function who(switches) {
    const all = el('details', '', el('summary', '', `Who switches: ${switches.length}`), el('ul', '', ...switches.map(([member, first]) => el('li', '', `${nameOf(member)} to ${called(first)}`))))
    all.open = !matchMedia('(max-width: 37.5rem)').matches
    return all
  }

  /** What the latest move brings. */
  function consequences() {
    if (!last) {
      return [
        el('h3', '', 'Give a task another orbit'),
        el('p', 'quiet', 'It moves at once, and here you see who switches.'),
      ]
    }
    const { name, to, is, why, switches } = last
    if (is === 'refused') return [el('h3', '', `${name} was not moved`), el('p', '', why ?? '')]
    return [
      el('h3', '', `${name} to ${named(to)}`),
      el('p', 'quiet', { going: 'On its way…', said: 'Moved.', lost: 'No answer came. Sent again, it still counts once.' }[is]),
      ...(switches.length ? [who(switches)] : [el('p', '', 'Nobody switches: everyone keeps their first task.')]),
    ]
  }

  return {
    /** @param {Parts} next */
    update(next) {
      if (!next.tasks) {
        moved.clear()
        last = undefined
      } else if (next.tasks !== parts.tasks) {
        // Tasks read after a move was written down say themselves where it stands.
        for (const { id, to } of written) if (moved.get(id) === to) moved.delete(id)
        written.clear()
      }
      parts = next
      draw()
    },
  }
}
