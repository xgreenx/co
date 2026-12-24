// The forms the owner speaks with, each beside what it is about.

import { called, el, moment, once } from '../dom.js'
import { sending } from './sending.js'

/** @import { Orbit, Parts, RoleSetup, Task, Word } from '../answers.js' */
/** @import { fields } from './fields.js' */
/** @import { Wait } from '../waiting.js' */

/** @type {[Orbit, string][]} */
const ORBITS = [['now', 'Now'], ['next', 'Next'], ['later', 'Later']]

/**
 * @param {Parameters<typeof sending>[0]} ask
 * @param {Parameters<typeof sending>[1]} say
 * @param {() => void} draw draws what waits again
 */
export function forms(ask, say, draw) {
  const send = sending(ask, say)
  /** What was answered here, by the question as it was read, with the time of the answer that the list had before it. @type {Map<string, { text: string, before: string | undefined }>} */
  const given = new Map()
  /** @param {Wait} wait */
  const read = ({ key, what, mark }) => `${key} ${mark ?? what}`
  /** Those whose answer he is about to change, which are open again until then. @type {Set<string>} */
  const changing = new Set()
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
      made ??= import('./fields.js').then(({ fields }) => fields(send))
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

  /** One that opens no form. @param {string} words @param {() => void} press */
  function plain(words, press) {
    const it = el('button', 'button', words)
    it.type = 'button'
    it.addEventListener('click', press)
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
    /** Sends a word that has no form. */
    send,
    /** The forms about the whole company. */
    company: [create, stop, stopped, goOn],
    /** Draws what stands still or runs slowly. @param {Parts} parts */
    update({ switches }) {
      const now = JSON.stringify(switches ?? null)
      if (now === drawn) return
      drawn = now
      stop.hidden = !!switches?.stopped
      goOn.hidden = stopped.hidden = !stop.hidden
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
    answered: (wait) => told(wait) !== undefined && !changing.has(read(wait)),
    /**
     * The forms at one that waits; none for one that is off the list.
     * @param {Wait} wait @param {'list' | 'tile'} where a tile says itself that an answer was written down
     */
    wait(wait, where = 'list') {
      const { n, mark, details, recommend, stand, task, what } = wait
      if (n === undefined ? !task : !mark) return []
      /** What blocks a task has no number, so an answer to it is a word about the task. @param {string} text @returns {Word} */
      const words = (text) => (n === undefined || !mark ? { says: 'about', task: `${task}`, text: `“${what}”: ${text}` } : { says: 'answer', item: n, mark, text })
      const brief = where === 'tile'
      /** @param {string} text */
      const keep = (text) => {
        given.set(read(wait), { text, before: wait.answered?.at })
        changing.delete(read(wait))
        draw()
      }
      const answer = told(wait)
      const line = el('p', 'given', answer ? `You answered: ${answer}` : 'You answered.')
      // On its page the list says it itself, with its time.
      const said = brief || !wait.answered ? [line] : []
      if (answer !== undefined && !changing.has(read(wait))) {
        return [...said, el('div', 'buttons', plain('Change it', () => { changing.add(read(wait)); draw() }))]
      }
      const choices = (details?.choices ?? []).map(({ say }) => {
        const one = button(brief ? say : `Answer: ${say}`, ({ answer }) => answer(words, wait, keep, brief, say))
        if (say === recommend) {
          one.classList.add('advise')
          if (brief) one.append(el('small', '', 'advised'))
        }
        return one
      })
      // Where a button of its own ends it, that one is the advice.
      if (!choices.length && recommend && !stand) {
        const one = button('As advised', ({ answer }) => answer(words, wait, keep, brief, recommend))
        one.classList.add('advise', 'whole')
        one.append(el('small', '', recommend))
        choices.push(one)
      }
      const own = button(choices.length ? 'Another answer' : 'Answer', ({ answer }) => answer(words, wait, keep, brief))
      const last = answer !== undefined
        ? [plain('Keep it', () => { changing.delete(read(wait)); draw() })]
        : n === undefined ? [] : [button('Later', ({ later }) => later(n, wait))]
      const all = el('div', 'buttons says', ...choices, own, ...last)
      // An item whose question alone was edited has another mark behind the same buttons.
      all.dataset.mark = mark ?? what
      return answer === undefined ? [all] : [...said, all]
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
