// What was done in a task: its merges, what the owner decided and what was asked of the owner, the newest first.

import { day, el, linked, swap } from './dom.js'
import { reading } from './source.js'

/** @import { Done, Outcome, Past } from './answers.js' */

/** How what was asked of the owner ended. @type {Record<Exclude<Outcome['how'], 'ran'>, string>} */
const ENDS = {
  merged: 'merged',
  closed: 'closed unmerged',
  approved: 'you approved it',
  rejected: 'you rejected it',
  removed: 'taken off your list',
  started: 'you started it',
  published: 'published',
}

/** @param {Outcome} ended */
const end = (ended) => (ended.how === 'ran' ? `its run ended: ${ended.conclusion ?? 'nobody knows how'}` : ENDS[ended.how])

/** What was done, and what became of it. @param {Done} entry @returns {[(Node | string)[], string]} */
function told(entry) {
  switch (entry.kind) {
    case 'merged':
      return [linked(entry.pr), 'merged']
    case 'decided':
      return [[entry.text ?? `${entry.id}, not shown here`], entry.replaced_by ? `you decided, replaced by ${entry.replaced_by}` : 'you decided']
    case 'asked':
      return [[entry.text ?? `Item ${entry.n}, not shown here`], `asked of you: ${end(entry.ended)}`]
  }
}

/** @param {Done} entry */
function line(entry) {
  const [what, became] = told(entry)
  return el('li', '', el('span', '', ...what, el('small', '', became)), el('time', '', day(entry.at ?? entry.day)))
}

/**
 * The history of one task, a part at a time.
 * @param {(task: string, before: string | undefined, signal: AbortSignal) => Promise<Past>} read
 */
export function past(read) {
  const further = el('button', 'button', '')
  further.type = 'button'
  further.addEventListener('click', () => void older())
  const body = el('div', '')
  const place = el('section', 'past', el('h3', '', 'What was done'), body, further)
  /** @type {string | undefined} */
  let id
  /** None while the first part is on its way, null when it did not come. @type {Past | null | undefined} */
  let held
  const newest = reading((signal) => read(/** @type {string} */ (id), undefined, signal), (answer) => {
    held = answer
    draw()
  }, () => {
    // What was read stays when a later answer does not come.
    held ??= null
    draw()
  })
  /** The read of an earlier part that is on its way. @type {AbortController | undefined} */
  let digs
  /** Whether the last read of an earlier part got no answer. */
  let failed = false

  function draw() {
    if (!held) {
      const again = el('button', 'button', 'Read again')
      again.type = 'button'
      again.addEventListener('click', newest.again)
      further.hidden = true
      return swap(body, el('div', '', el('p', 'quiet', held === null ? 'The history has no answer now.' : 'Reading the history…'), ...(held === null ? [again] : [])))
    }
    const { entries, next, hidden } = held
    further.textContent = digs ? 'Reading…' : failed ? 'No answer. Read again' : 'Earlier'
    further.ariaDisabled = String(!!digs)
    further.hidden = !next
    swap(body, el('div', '',
      entries.length ? el('ul', 'decided', ...entries.map(line)) : el('p', 'quiet', 'Nothing done yet.'),
      ...(hidden ? [el('p', 'quiet', `${hidden} more not shown here.`)] : [])))
  }

  async function older() {
    const before = held?.next
    if (!id || !before || digs) return
    const { signal } = (digs = new AbortController())
    draw()
    const answer = await read(id, before, signal).catch(() => null)
    if (signal.aborted) return
    digs = undefined
    failed = !answer
    if (answer && held?.next === before) held = { entries: [...held.entries, ...answer.entries], next: answer.next, hidden: held.hidden + answer.hidden }
    draw()
  }

  function clear() {
    newest.stop()
    digs?.abort()
    id = held = digs = undefined
    failed = false
    body.replaceChildren()
  }

  return {
    place,
    /** Reads the newest part. @param {string} task */
    show(task) {
      if (task !== id) clear()
      id = task
      draw()
      newest.again()
    },
    clear,
  }
}
