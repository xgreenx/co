// What was done in a task: its merges, what the owner decided and what was asked of the owner, the newest first.

import { day, el, linked, swap } from './dom.js'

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
  /** The read that is on its way. @type {AbortController | undefined} */
  let reads
  let digs = false

  function draw() {
    if (!held) {
      const again = el('button', 'button', 'Read again')
      again.type = 'button'
      again.addEventListener('click', () => void newest())
      further.hidden = true
      return swap(body, el('div', '', el('p', 'quiet', held === null ? 'The history has no answer now.' : 'Reading the history…'), ...(held === null ? [again] : [])))
    }
    const { entries, next, hidden } = held
    further.textContent = digs ? 'Reading…' : 'Earlier'
    further.ariaDisabled = String(digs)
    further.hidden = !next
    swap(body, el('div', '',
      entries.length ? el('ul', 'decided', ...entries.map(line)) : el('p', 'quiet', 'Nothing done yet.'),
      ...(hidden ? [el('p', 'quiet', `${hidden} more not shown here.`)] : [])))
  }

  async function newest() {
    if (!id) return
    reads?.abort()
    digs = false
    const { signal } = (reads = new AbortController())
    const answer = await read(id, undefined, signal).catch(() => null)
    if (signal.aborted) return
    // What was read stays when a later answer does not come.
    held = answer ?? held ?? null
    draw()
  }

  async function older() {
    const before = held?.next
    if (!id || !before || digs) return
    digs = true
    draw()
    const { signal } = (reads = new AbortController())
    const answer = await read(id, before, signal).catch(() => null)
    if (signal.aborted) return
    digs = false
    if (answer && held) held = { entries: [...held.entries, ...answer.entries], next: answer.next, hidden: held.hidden + answer.hidden }
    draw()
  }

  function clear() {
    reads?.abort()
    id = held = undefined
    digs = false
    body.replaceChildren()
  }

  return {
    place,
    /** Reads the newest part. @param {string} task */
    show(task) {
      if (task !== id) clear()
      id = task
      draw()
      void newest()
    },
    clear,
  }
}
