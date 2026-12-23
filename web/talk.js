// A talk: one line with the newest sentence, which opens to all that was said, the newest last. It stands in any place
// and reads any talk.

import { clock, day, el, linked, term } from './dom.js'

/** @import { Said, Settled, Talk, WordReader } from './answers.js' */

/** Reads a talk, below `before` where that is given. @typedef {(before: string | undefined, signal: AbortSignal) => Promise<Talk>} Read */

/** The decisions that stand on a sentence. @param {Settled[]} settled */
const outcome = (settled) =>
  settled.map(({ id, text, replaced_by }) =>
    el('p', `settled${replaced_by ? ' over' : ''}`, el('small', '', replaced_by ? `Decision, replaced by ${replaced_by}` : 'Decision'), text ?? `${id}, not shown here`),
  )

/** Whether those who were asked have read a sentence. @param {WordReader[]} readers */
function reading(readers) {
  const asked = readers.filter((reader) => reader.asked)
  const names = (/** @type {WordReader[]} */ some) => some.map(({ member }) => member ?? 'a member').join(', ')
  const read = asked.filter((reader) => reader.read)
  const until = asked.find((reader) => reader.until)?.until
  if (read.length) return `Read by ${names(read)}${until ? `, waits ${term(until)}` : ''}`
  return asked.length ? `Not read yet by ${names(asked)}` : 'On its way'
}

/** @param {Said} entry */
function line(entry) {
  const time = entry.at ? clock(new Date(entry.at)) : ''
  /** @param {...string} words */
  const foot = (...words) => el('small', 'quiet', [...words, time].filter(Boolean).join(' · '))
  if (entry.kind === 'answer') {
    return el('li', 'theirs', el('p', '', ...(entry.text === null ? ['An answer that is not shown here'] : linked(entry.text))), foot(entry.by ?? 'A member'))
  }
  const words = entry.kind === 'word' ? foot(reading(entry.readers)) : foot()
  return el('li', 'yours', el('p', '', ...linked(entry.text)), words, ...outcome(entry.settled))
}

/** The newest answer over what is held: what is older than its last entry stays. @param {Talk} fresh @param {Talk} held @returns {Talk} */
export function joined(fresh, held) {
  const last = fresh.entries.at(-1)?.place
  const at = held.entries.findIndex(({ place }) => place === last)
  const older = at < 0 ? [] : held.entries.slice(at + 1)
  if (!older.length) return fresh
  // The two may count the same one, and the window says only whether there are any.
  return { entries: [...fresh.entries, ...older], next: held.next, hidden: Math.max(fresh.hidden, held.hidden) }
}

/** A sentence in one line, with who said it. @param {Said} entry */
const brief = (entry) => `${entry.kind === 'answer' ? (entry.by ?? 'A member') : 'You'}: ${entry.text ?? 'not shown here'}`

export function talk() {
  const last = el('span', 'quiet last')
  const mail = el('button', 'mail', el('b', '', 'Talk'), last)
  mail.type = 'button'
  mail.ariaExpanded = 'false'
  const log = el('div', 'log')
  log.tabIndex = 0
  log.role = 'region'
  log.ariaLabel = 'What was said'
  log.hidden = true
  const place = el('section', 'talk', mail, log)
  mail.addEventListener('click', () => {
    log.hidden = !log.hidden
    mail.ariaExpanded = `${!log.hidden}`
    headline()
    if (log.hidden) return
    log.scrollTop = log.scrollHeight
    log.scrollIntoView({ block: 'nearest' })
  })

  /** Which talk stands here. @type {string | undefined} */
  let id
  /** @type {Read | undefined} */
  let read
  /** Its talk; none while the first answer is on its way, null when that did not come. @type {Talk | null | undefined} */
  let held
  /** The lines that stand in the log, each by what it was drawn from, so that a link in one keeps the keyboard. @type {Map<string, HTMLElement>} */
  let lines = new Map()
  const earlier = el('button', 'button')
  earlier.addEventListener('click', () => void older())
  /** The read of the newest entries that is on its way, and that of older ones. @type {AbortController | undefined} */
  let reads
  /** @type {AbortController | undefined} */
  let digs

  function headline() {
    const newest = held?.entries[0]
    last.textContent = !log.hidden ? '' : newest ? brief(newest) : held ? 'Nothing said here yet' : held === null ? 'No answer now' : ''
  }

  function draw() {
    headline()
    const { scrollTop, scrollHeight, clientHeight } = log
    const down = scrollHeight - scrollTop - clientHeight < 40
    const { activeElement } = document
    const inside = log !== activeElement && log.contains(activeElement)
    if (!held) {
      const again = el('button', 'button', 'Read again')
      again.addEventListener('click', () => void newest())
      return log.replaceChildren(
        el('p', 'none quiet', held === null ? 'The talk has no answer now.' : 'Reading the talk…'),
        ...(held === null ? [again] : []),
      )
    }
    const { entries, next, hidden } = held
    /** @type {HTMLElement[]} */
    const days = []
    /** @type {typeof lines} */
    const drawn = new Map()
    // The day beside a time is the reader's own, as the time is.
    for (const [date, own] of Map.groupBy(entries.toReversed(), (entry) => day(entry.at ?? entry.day))) {
      const list = own.map((entry) => {
        const key = JSON.stringify(entry)
        const item = lines.get(key) ?? line(entry)
        drawn.set(key, item)
        return item
      })
      days.push(el('h3', '', date), el('ul', '', ...list))
    }
    lines = drawn
    earlier.textContent = digs ? 'Reading…' : 'Earlier'
    earlier.ariaDisabled = String(!!digs)
    log.replaceChildren(
      ...(next ? [earlier] : []),
      ...(hidden ? [el('p', 'none quiet', 'Some of what was said is not shown here.')] : []),
      ...(days.length ? days : [el('p', 'none quiet', 'Nothing said here yet.')]),
    )
    if (inside && activeElement instanceof HTMLElement) (activeElement.isConnected ? activeElement : log).focus({ preventScroll: true })
    if (down) log.scrollTop = log.scrollHeight
    else log.scrollTop = scrollTop
  }

  async function newest() {
    if (!read) return
    reads?.abort()
    const mine = (reads = new AbortController())
    const answer = await read(undefined, mine.signal).catch(() => null)
    if (mine.signal.aborted) return
    // What was read stays when a later answer does not come.
    const now = answer ? (held ? joined(answer, held) : answer) : (held ?? null)
    if (held !== undefined && JSON.stringify(now) === JSON.stringify(held)) return
    held = now
    draw()
  }

  async function older() {
    const before = held?.next
    if (!read || !before || digs) return
    const mine = (digs = new AbortController())
    draw()
    const answer = await read(before, mine.signal).catch(() => null)
    if (mine.signal.aborted) return
    digs = undefined
    const from = log.scrollHeight - log.scrollTop
    // Many new ones may have moved the end meanwhile: then the older ones are asked for again.
    if (answer && held?.next === before) {
      held = { entries: [...held.entries, ...answer.entries], next: answer.next, hidden: held.hidden + answer.hidden }
    }
    draw()
    log.scrollTop = log.scrollHeight - from
  }

  return {
    place,
    /** Shows the talk named `name`, which `reader` reads. @param {string} name @param {Read} reader */
    show(name, reader) {
      if (name === id) return
      this.clear()
      id = name
      read = reader
      draw()
      void newest()
    },
    /** Reads what was said since. */
    again: () => void newest(),
    /** No text of a talk that may no longer be shown stays in the page. */
    clear() {
      reads?.abort()
      digs?.abort()
      reads = digs = id = read = held = undefined
      lines = new Map()
      last.textContent = ''
      log.replaceChildren()
    },
  }
}
