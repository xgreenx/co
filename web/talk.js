// A talk: all that was said, the newest last. It stands in any place and reads any talk.

import { clock, day, el, linked, term } from './dom.js'
import { attached } from './files.js'
import { nameOf } from './named.js'
import { field } from './say/field.js'
import { reading as reads } from './source.js'
import { svg } from './svg.js'

/** @import { Said, Settled, Talk, Word, WordReader } from './answers.js' */
/** @import { sending, Went } from './say/sending.js' */

/** Reads a talk, below `before` where that is given. @typedef {(before: string | undefined, signal: AbortSignal) => Promise<Talk>} Read */

const SENDING = 'Sent. Waiting for the answer\u2026'

/** The decisions that stand on a sentence. @param {Settled[]} settled */
const outcome = (settled) =>
  settled.map(({ id, text, replaced_by }) =>
    el('p', `settled${replaced_by ? ' over' : ''}`, el('small', '', replaced_by ? `Decision, replaced by ${replaced_by}` : 'Decision'), text ?? `${id}, not shown here`),
  )

/** Whether those who were asked have read a sentence. @param {WordReader[]} readers */
function reading(readers) {
  const asked = readers.filter((reader) => reader.asked)
  const names = (/** @type {WordReader[]} */ some) => some.map(({ member }) => (member ? nameOf(member) : 'a member')).join(', ')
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
    return el('li', 'theirs', el('p', '', ...(entry.text === null ? ['An answer that is not shown here'] : linked(entry.text))), foot(entry.by ? nameOf(entry.by) : 'A member'))
  }
  const words = entry.kind === 'word' ? foot(reading(entry.readers)) : foot()
  return el('li', 'yours', el('p', '', ...linked(entry.text)), ...attached((entry.kind === 'word' && entry.files) || []), words, ...outcome(entry.settled))
}

/** One that waits on the owner, with the buttons that answer it. @typedef {{ place: HTMLElement, since: string, open: boolean }} Asked */

/** Whether a sentence was said after `since`; one without a time stands at the start of its day. @param {Said} entry @param {string} since */
const after = (entry, since) => (entry.at ? Date.parse(entry.at) > Date.parse(since) : entry.day > since.slice(0, 10))

/** The newest answer over what is held: what is older than its last entry stays. @param {Talk} fresh @param {Talk} held @returns {Talk} */
export function joined(fresh, held) {
  const last = fresh.entries.at(-1)?.place
  const at = held.entries.findIndex(({ place }) => place === last)
  const older = at < 0 ? [] : held.entries.slice(at + 1)
  if (!older.length) return fresh
  // The two may count the same one, and the window says only whether there are any.
  return { entries: [...fresh.entries, ...older], next: held.next, hidden: Math.max(fresh.hidden, held.hidden) }
}

/** @param {ReturnType<typeof sending>} send */
export function talk(send) {
  const log = el('div', 'log')
  log.tabIndex = 0
  log.role = 'region'
  log.ariaLabel = 'What was said'
  const foot = el('div', 'write')
  const place = el('section', 'talk', log, foot)
  /** What was typed or picked in each talk and not sent, until the page is loaded again. @type {Map<string, HTMLElement[]>} */
  const drafts = new Map()

  /** The field below the talk. @param {(text: string) => Word} word */
  function writes(word) {
    const own = field('Write here')
    own.rows(1)
    const go = el('button', 'button advise', svg('svg', { viewBox: '0 0 24 24', 'aria-hidden': 'true' }, svg('path', { d: 'M12 19V5m-6 6 6-6 6 6' })))
    go.type = 'button'
    go.ariaLabel = go.title = 'Send'
    const inputs = el('fieldset', '', own.tools, own.place, go)
    inputs.ariaLabel = 'Write in this talk'
    const told = el('p', 'going')
    told.role = 'status'
    const check = () => {
      go.disabled = !own.ready()
    }

    /** @param {string} why */
    function edit(why) {
      inputs.disabled = false
      told.replaceChildren(why)
      check()
      // The browser drops the focus of what was disabled to what holds it, and Safari only some time later.
      const at = document.activeElement
      if (at?.contains(inputs) || inputs.contains(at)) own.focus()
    }

    /** @param {Went} answer */
    function went(answer) {
      if ('refused' in answer) return edit(answer.refused)
      if ('said' in answer) {
        own.clear()
        edit('')
        log.scrollTop = log.scrollHeight
        return newest.again()
      }
      /** @param {string} words @param {() => void} press */
      const button = (words, press) => {
        const made = el('button', 'button', words)
        made.type = 'button'
        made.addEventListener('click', press)
        return made
      }
      const again = button('Send it again', () => {
        told.replaceChildren(SENDING)
        void answer.again().then(went)
      })
      told.replaceChildren('No answer came. Sent again, it still counts once.', again, button('Leave it', () => edit('')))
    }

    async function press() {
      if (inputs.disabled || !own.ready()) return
      inputs.disabled = true
      told.replaceChildren(SENDING)
      went(await send(word(own.text()), own.files()))
    }
    go.addEventListener('click', () => void press())
    inputs.addEventListener('input', check)
    inputs.addEventListener('keydown', (event) => {
      if (event.key !== 'Enter' || event.shiftKey || !(event.target instanceof HTMLTextAreaElement)) return
      // On a phone the key makes a new line, and in a word that is still being composed it ends the word.
      if (event.isComposing || !matchMedia('(pointer: fine)').matches) return
      event.preventDefault()
      if (!event.repeat) void press()
    })
    check()
    return [told, inputs]
  }

  /** Which talk stands here. @type {string | undefined} */
  let id
  /** @type {Read | undefined} */
  let read
  /** Its talk; none while the first answer is on its way, null when that did not come. @type {Talk | null | undefined} */
  let held
  /** The lines that stand in the log, each by what it was drawn from, so that a link in one keeps the keyboard. @type {Map<string, HTMLElement>} */
  let lines = new Map()
  /** What waits on the owner in it, the oldest first. @type {Asked[]} */
  let asks = []
  /** Whether it was just opened, so that its first answer still says where it stands. */
  let opens = false
  const earlier = el('button', 'button')
  earlier.addEventListener('click', () => void older())
  /** Reads the newest entries. What was read stays when a later answer does not come. */
  const newest = reads((signal) => /** @type {Read} */ (read)(undefined, signal), (answer) => put(held ? joined(answer, held) : answer), () => put(held ?? null))
  /** The read of older entries that is on its way. @type {AbortController | undefined} */
  let digs
  /** Whether the last read of older entries got no answer. */
  let failed = false

  function draw() {
    const { scrollTop, scrollHeight, clientHeight } = log
    const down = scrollHeight - scrollTop - clientHeight < 40
    const { activeElement } = document
    const inside = log !== activeElement && log.contains(activeElement)
    const refocus = () => {
      if (inside && activeElement instanceof HTMLElement) (activeElement.isConnected ? activeElement : log).focus({ preventScroll: true })
    }
    if (!held) {
      const again = el('button', 'button', 'Read again')
      again.addEventListener('click', newest.again)
      log.replaceChildren(
        el('p', 'none quiet', held === null ? 'The talk has no answer now.' : 'Reading the talk…'),
        ...(held === null ? [again] : []),
        ...(asks.length ? [el('ul', '', ...asks.map(waits))] : []),
      )
      refocus()
      return stand()
    }
    const { entries, next, hidden } = held
    /** @type {HTMLElement[]} */
    const days = []
    /** @type {typeof lines} */
    const drawn = new Map()
    // The day beside a time is the reader's own, as the time is.
    /** All that stands here in the order of its time: each question before the first sentence that is newer. @type {(Said | Asked)[]} */
    const all = entries.toReversed()
    for (const one of asks) {
      const at = all.findIndex((other) => !('since' in other) && after(other, one.since))
      all.splice(at < 0 ? all.length : at, 0, one)
    }
    for (const [date, own] of Map.groupBy(all, (one) => day('since' in one ? one.since : (one.at ?? one.day)))) {
      const list = own.map((entry) => {
        if ('since' in entry) return waits(entry)
        const key = JSON.stringify(entry)
        const item = lines.get(key) ?? line(entry)
        drawn.set(key, item)
        return item
      })
      days.push(el('h3', '', date), el('ul', '', ...list))
    }
    lines = drawn
    earlier.textContent = digs ? 'Reading…' : failed ? 'No answer. Read again' : 'Earlier'
    earlier.ariaDisabled = String(!!digs)
    log.replaceChildren(
      ...(next ? [earlier] : []),
      ...(hidden ? [el('p', 'none quiet', 'Some of what was said is not shown here.')] : []),
      ...(days.length ? days : [el('p', 'none quiet', 'Nothing said here yet.')]),
    )
    refocus()
    if (opens) return stand()
    if (down) log.scrollTop = log.scrollHeight
    else log.scrollTop = scrollTop
  }

  /** @param {Asked} one */
  const waits = ({ place }) => {
    const line = place.parentElement ?? el('li', 'asked')
    line.replaceChildren(place)
    return line
  }

  /** Goes to the oldest question that is open, else to the newest sentence. */
  function stand() {
    const first = asks.find(({ open }) => open)?.place
    if (first) {
      const box = log.getBoundingClientRect()
      // The page may still grow into its place, and is measured smaller than it is.
      log.scrollTop += ((first.getBoundingClientRect().top - box.top) * log.offsetHeight) / (box.height || 1)
    }
    else log.scrollTop = log.scrollHeight
    // What comes with the first answer moves it once more.
    if (held !== undefined) opens = false
  }

  /** @param {Talk | null} now */
  function put(now) {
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
    failed = !answer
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
    /**
     * Shows the talk named `name`, which `reader` reads; what is typed below it goes out as `word`.
     * What waits on the owner in it stands among the sentences, by its time.
     * @param {string} name @param {Read} reader @param {(text: string) => Word} word @param {Asked[]} asked
     */
    show(name, reader, word, asked) {
      const sorted = asked.toSorted((a, b) => Date.parse(a.since) - Date.parse(b.since))
      const same = sorted.length === asks.length && sorted.every(({ place }, i) => place === asks[i]?.place)
      if (name === id) {
        asks = sorted
        return same ? undefined : draw()
      }
      this.clear()
      asks = sorted
      id = name
      read = reader
      const draft = drafts.get(name) ?? writes(word)
      drafts.set(name, draft)
      foot.replaceChildren(...draft)
      draw()
      newest.again()
    },
    /** Stands at what waits longest on the owner, else at the newest sentence. */
    opened() {
      opens = true
      stand()
    },
    /** Reads what was said since. */
    again: () => void (id && newest.again()),
    /** No text of a talk that may no longer be shown stays in the page. */
    clear() {
      newest.stop()
      digs?.abort()
      digs = id = read = held = undefined
      failed = false
      asks = []
      opens = false
      lines = new Map()
      log.replaceChildren()
      foot.replaceChildren()
    },
  }
}
