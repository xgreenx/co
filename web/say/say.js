// The forms the owner speaks with, each beside what it is about.

import { called, el, moment, once } from '../dom.js'

/** @import { Orbit, Parts, RoleSetup, Task, Word } from '../answers.js' */
/** @import { fields } from './fields.js' */
/** @import { Wait } from '../waiting.js' */

/** @type {[Orbit, string][]} */
const ORBITS = [['now', 'Now'], ['next', 'Next'], ['later', 'Later']]

/**
 * @param {Parameters<typeof fields>[0]} ask the sentence of a word
 * @param {Parameters<typeof fields>[1]} send
 * @param {() => void} draw draws what waits again
 */
export function forms(ask, send, draw) {
  /** What was answered here, by the question as it was read, with the time of the answer that the list had before it. @type {Map<string, { text: string, before: string | undefined }>} */
  const given = new Map()
  /** @param {Wait} wait */
  const read = ({ n, mark }) => `${n} ${mark}`
  /** What he answered: here, until the list has it itself; null where its words are not shown. @param {Wait} wait */
  const told = (wait) => {
    const here = given.get(read(wait))
    const { answered } = wait
    if (here === undefined) return answered?.words
    if (!answered || answered.at === here.before) return here.text
    // From here on the list says it, so one that is asked anew is open again.
    given.delete(read(wait))
    return answered.words
  }
  /** The files of the forms, fetched with the first one that opens. @type {Promise<ReturnType<typeof fields>> | undefined} */
  let made
  let opening = false

  /** @param {string} words @param {(form: ReturnType<typeof fields>) => void} press */
  function button(words, press) {
    const it = el('button', 'button', words)
    it.type = 'button'
    it.addEventListener('keydown', once)
    it.addEventListener('click', async ({ detail }) => {
      // The click acts, so the second of two quick ones must not act once more.
      if (detail > 1 || opening) return
      opening = true
      made ??= import('./fields.js').then(({ fields }) => fields(ask, send))
      const all = await made.catch(() => null)
      opening = false
      if (all) return press(all)
      // A browser keeps a file that failed as failed until the page is loaded again.
      const again = el('button', 'button', 'The form did not load. Load the page again')
      again.type = 'button'
      again.addEventListener('click', () => location.reload())
      it.replaceWith(again)
      again.focus()
    })
    return it
  }

  /** A form that turns something on or off. @param {string} words @param {string} note @param {Word} word */
  const turn = (words, note, word) => button(words, ({ open }) => open({ title: words, note, make: () => word }))

  const create = button('New task', ({ task }) => task())
  const stop = turn('Stop all work', 'At once, for everybody.', { says: 'stop' })
  const goOn = turn('Let all work go on', 'At once, for everybody.', { says: 'go_on' })
  const stopped = el('span', 'quiet')
  goOn.hidden = stopped.hidden = true
  const machine = /** @type {HTMLElement} */ (document.getElementById('machine'))
  /** What the last answer said, so a new one with the same leaves the button that has the keyboard. */
  let drawn = ''

  return {
    /** The forms about the whole company. */
    company: [create, stop, stopped, goOn],
    /** Draws what stands still or runs slowly. @param {Parts} parts */
    update({ switches }) {
      const now = JSON.stringify(switches ?? null)
      if (now === drawn) return
      drawn = now
      goOn.hidden = stopped.hidden = !switches?.stopped
      stopped.textContent = switches?.stopped ? `All work stands still since ${moment(switches.stopped)}` : ''
      const quiet = switches?.quiet
      machine.hidden = !quiet
      if (!quiet) return machine.replaceChildren()
      machine.replaceChildren(
        el('span', 'quiet', quiet.since ? `This machine builds one thing at a time since ${moment(quiet.since)}` : 'This machine builds at full speed'),
        quiet.since
          ? turn('Build at full speed', 'What runs goes on.', { says: 'quiet', on: false })
          : turn('Build slowly', 'One build at a time, on the slow cores. Nothing that runs stops.', { says: 'quiet', on: true }),
      )
    },
    /** Whether it was answered, here or before. @param {Wait} wait */
    answered: (wait) => told(wait) !== undefined,
    /**
     * The forms at one that waits; none for one that is off the list.
     * @param {Wait} wait @param {'list' | 'tile'} where a tile says itself that an answer was written down
     */
    wait(wait, where = 'list') {
      const { n, mark, details, recommend } = wait
      if (n === undefined || !mark) return []
      const brief = where === 'tile'
      /** @param {string} text */
      const keep = (text) => {
        given.set(read(wait), { text, before: wait.answered?.at })
        draw()
      }
      const choices = (details?.choices ?? []).map(({ say }) => {
        const one = button(brief ? say : `Answer: ${say}`, ({ answer }) => answer(n, mark, wait, keep, brief, say))
        if (say === recommend) {
          one.classList.add('advise')
          if (brief) one.append(el('small', '', 'advised'))
        }
        return one
      })
      const own = button(choices.length ? 'Another answer' : 'Answer', ({ answer }) => answer(n, mark, wait, keep, brief))
      const answer = told(wait)
      const all = el('div', 'buttons says', ...choices, own, button('Later', ({ later }) => later(n, wait)))
      // An item whose question alone was edited has another mark behind the same buttons.
      all.dataset.mark = mark
      const line = el('p', 'given', answer ? `You answered: ${answer}` : 'You answered.')
      if (brief) return answer === undefined ? [all] : [line]
      // The list says it itself, with its time.
      return answer === undefined || wait.answered ? [all] : [line, all]
    },
    /** The forms at a role. @param {RoleSetup} role */
    role({ id, title, members }) {
      /** @param {boolean} more @returns {Parameters<typeof button>[1]} */
      const staff = (more) => ({ open }) => open({ title, note: 'The manager does it.', make: () => ({ says: 'staff', role: id, more }) })
      return el('div', 'buttons says', button('One more', staff(true)), ...(members.length ? [button('One fewer', staff(false))] : []))
    },
    /** The forms at a task. @param {Task} task @param {Parts} parts */
    task(task, { members }) {
      const names = members?.members.map(({ name }) => name) ?? []
      const on = new Set(task.rows.flatMap(({ owners }) => owners))
      const near = [...names.filter((name) => on.has(name)), ...names.filter((name) => !on.has(name))]
      const free = names.filter((name) => !on.has(name))
      const moves = ORBITS.filter(([orbit]) => orbit !== task.orbit).map(([to, words]) =>
        button(`Move to ${words}`, ({ open }) => open({ title: called(task), make: () => ({ says: 'orbit', task: task.id, to }) })),
      )
      const people = [
        ...(near.length ? [button('Write to a member', ({ line }) => line(near))] : []),
        ...(free.length ? [button('Put somebody on it', ({ assign }) => assign(task, free))] : []),
      ]
      const pause = task.paused
        ? turn('Let it go on', 'Members may take its free pieces again.', { says: 'pause', task: task.id, on: false })
        : turn('Pause it', 'Nobody starts anything new in it. What runs goes on to its end, its merges too.', { says: 'pause', task: task.id, on: true })
      const own = task.merges_without_owner
        ? turn('Show me every request first', 'Nothing of it merges without your yes.', { says: 'free', task: task.id, on: false })
        : turn('Only critical requests need me', 'The others merge once their checks and reviews are done.', { says: 'free', task: task.id, on: true })
      const all = el('div', 'buttons says', ...moves, ...people, pause, own)
      // Their forms name the task and the members, which the buttons don't show.
      all.dataset.about = [called(task), ...near].join(', ')
      return all
    },
  }
}
