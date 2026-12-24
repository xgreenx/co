// A talk: all that was said, the newest last. It stands in any place and reads any talk.

import { clock, day, el, linked, moment, term } from './dom.js'
import { attached } from './files.js'
import { nameOf } from './named.js'
import { field } from './say/field.js'
import { reading as reads } from './source.js'
import { svg } from './svg.js'

/** @import { Said, Settled, Stands, Talk, Word, WordReader } from './answers.js' */
/** @import { sending, Went } from './say/sending.js' */

/** Reads a talk, below `before` where that is given. @typedef {(before: string | undefined, signal: AbortSignal) => Promise<Talk>} Read */

const SENDING = 'Sent. Waiting for the answer\u2026'
/** A member reads a word within seconds, or at the end of the step it is in. */
const LATE_MS = 2 * 60_000

/** How long until a word that nobody has read is late, in ms; none for any other. @param {Said} entry */
const patience = (entry) => (entry.kind === 'word' && (entry.stands?.is === 'sent' || entry.stands?.is === 'unsent') ? Date.parse(entry.stands.since) + LATE_MS - Date.now() : undefined)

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

/** Who has a word that is not answered yet, and what they wait for. @param {Extract<Stands, { by: string | null }>} stands @param {WordReader[]} readers */
function having({ is, by, since }, readers) {
  const until = readers.find((reader) => reader.member === by && reader.until)?.until
  const has = [by ? nameOf(by) : 'A member', is === 'writing' ? 'is on it' : 'has it', ...(since ? [`since ${moment(since)}`] : [])].join(' ') + (until ? `, waits ${term(until)}` : '')
  const said = el('strong', is, has)
  // Three dots that move, as where somebody writes.
  if (is === 'writing') said.prepend(el('span', 'dots', el('i', ''), el('i', ''), el('i', '')))
  return said
}

/** @param {Extract<Stands, { is: 'unsent' | 'sent' }>} stands @param {boolean} late */
const sent = (stands, late) => {
  if (stands.is === 'unsent') return late ? 'Not sent to anybody yet' : 'On its way'
  const to = stands.to && nameOf(stands.to)
  if (late) return `Nobody has read it yet${to ? `, it waits for ${to}` : ''}`
  return to ? `Sent to ${to}` : 'Sent'
}

/** @param {Said} entry */
function line(entry) {
  const time = entry.at ? clock(new Date(entry.at)) : ''
  /** @param {...string} words */
  const foot = (...words) => el('small', 'quiet', [...words, time].filter(Boolean).join(' · '))
  if (entry.kind === 'answer') {
    return el('li', 'theirs', el('p', '', ...(entry.text === null ? ['An answer that is not shown here'] : linked(entry.text))), foot(entry.by ? nameOf(entry.by) : 'A member'))
  }
  const words = entry.kind === 'word' && !entry.stands ? foot(reading(entry.readers)) : foot()
  if (entry.kind === 'word' && entry.stands) {
    const { stands, readers } = entry
    words.prepend(stands.is === 'sent' || stands.is === 'unsent' ? el('strong', 'sent', sent(stands, Number(patience(entry)) <= 0)) : having(stands, readers), ...(time ? [' · '] : []))
  }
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

/** Makes `children` what `parent` holds. What stays is not taken out: Safari ends a scroll that goes on, and the keyboard loses its place. @param {HTMLElement} parent @param {HTMLElement[]} children */
function fill(parent, children) {
  const stays = new Set(children)
  for (const old of [...parent.children]) if (!(old instanceof HTMLElement && stays.has(old))) old.remove()
  children.forEach((one, i) => {
    if (parent.children[i] !== one) parent.insertBefore(one, parent.children[i] ?? null)
  })
}

/** @param {ReturnType<typeof sending>} send */
export function talk(send) {
  const log = el('div', 'log')
  log.tabIndex = 0
  log.role = 'region'
  log.ariaLabel = 'What was said'
  const foot = el('div', 'write')
  /** Leads to what came below while he read. */
  const sign = el('button', 'button advise')
  sign.type = 'button'
  sign.hidden = true
  sign.addEventListener('click', below)
  const place = el('section', 'talk', log, el('div', 'fresh', sign), foot)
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
        look()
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
  /** The lines that stand in the log, in their order, each by its place in the talk or by its question, with what it was drawn from. @type {Map<string | HTMLElement, { from: string, line: HTMLElement }>} */
  let lines = new Map()
  /** Each day's head and list. @type {Map<string, [HTMLElement, HTMLElement]>} */
  let days = new Map()
  const less = el('p', 'none quiet', 'Some of what was said is not shown here.')
  const none = el('p', 'none quiet', 'Nothing said here yet.')
  /** Where each line stood when the log was measured: from its top to the line's, and to its end. @type {[string | HTMLElement, number, number][]} */
  let tops = []
  /** How high all of it was then. */
  let tall = 0
  /** What he pressed last, and where it stood. @type {[HTMLElement, number] | undefined} */
  let hand
  /** How far down the log stood when he last saw it. */
  let stood = 0
  /** Until the next word that nobody has read is late. @type {ReturnType<typeof setTimeout> | undefined} */
  let ages
  /** What came below while he read, and he has not seen. @type {Set<string | HTMLElement>} */
  const unseen = new Set()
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

  /** How far `one` stands from the top of all that the log holds. The page may still grow into its place, and is measured smaller than it is. @param {Element} one */
  function top(one) {
    const box = log.getBoundingClientRect()
    return log.scrollTop + ((one.getBoundingClientRect().top - box.top) * log.offsetHeight) / (box.height || 1)
  }

  /** Notes how far he is, and what he has seen. */
  function look() {
    if (!log.clientHeight) return
    const [from, to] = [log.scrollTop, log.scrollTop + log.clientHeight]
    if (from !== stood) hand = undefined
    stood = from
    // What a jump went past is not below any more.
    for (const [key, begins] of tops) if (begins < to) unseen.delete(key)
    sign.hidden = !unseen.size
    sign.textContent = `${unseen.size} new below`
  }

  /** Measures where each line stands. */
  function measure() {
    tall = log.scrollHeight
    tops = [...lines].map(([key, { line }]) => {
      const at = top(line)
      return [key, at, at + line.offsetHeight]
    })
  }

  /** Puts back what he sees where something above it grew, shrank, came or went. */
  function keep() {
    if (!log.clientHeight) return
    const { scrollTop, scrollHeight, clientHeight } = log
    // A log that shrank under him was already cut to its new end. Where he scrolled further down since, he was near the old one.
    const cut = scrollHeight < tall && scrollHeight - clientHeight - scrollTop < 1
    const from = !cut ? scrollTop : scrollTop <= stood ? stood : tall - clientHeight
    const seen = tops.filter(([, begins, ends]) => begins < from + clientHeight && ends > from)
    // What he pressed, then a line that begins in sight, then one that is cut.
    for (const [key, was] of [...(hand ? [hand] : []), ...seen.filter(([, begins]) => begins >= from), ...seen]) {
      const one = lines.get(key)?.line ?? (key instanceof HTMLElement && log.contains(key) ? key : undefined)
      if (!one) continue
      const moved = top(one) - was
      // Less is what rounding leaves, and a write would end a scroll that goes on.
      if (Math.abs(moved) >= 2) log.scrollTop = from + moved
      break
    }
    measure()
    look()
  }

  /** Goes to the first line that he has not seen. */
  function below() {
    const first = [...lines].find(([key]) => unseen.has(key))?.[1].line
    log.focus({ preventScroll: true })
    if (first) log.scrollTo({ top: top(first) - 12, behavior: matchMedia('(prefers-reduced-motion: reduce)').matches ? 'instant' : 'smooth' })
  }

  log.addEventListener('scroll', () => (log.scrollHeight === tall ? look() : keep()), { passive: true })
  // Once he scrolls himself, the first answer moves nothing.
  for (const moves of ['wheel', 'touchmove']) log.addEventListener(moves, () => void (opens = false), { passive: true })
  // What he presses stays under his hand, also where it unfolds.
  log.addEventListener('click', ({ target }) => {
    look()
    if (target instanceof HTMLElement) hand = [target, top(target)]
  }, { capture: true })
  const grows = new ResizeObserver(keep)
  grows.observe(log)

  function draw() {
    /** Whether he is at the end. */
    const follows = log.scrollHeight - log.scrollTop - log.clientHeight < 40
    const { activeElement } = document
    const inside = log !== activeElement && log.contains(activeElement)
    const refocus = () => {
      if (inside && activeElement instanceof HTMLElement && document.activeElement !== activeElement) (activeElement.isConnected ? activeElement : log).focus({ preventScroll: true })
    }
    if (!held) {
      const again = el('button', 'button', 'Read again')
      again.addEventListener('click', newest.again)
      forget()
      log.replaceChildren(
        el('p', 'none quiet', held === null ? 'The talk has no answer now.' : 'Reading the talk…'),
        ...(held === null ? [again] : []),
        ...(asks.length ? [el('ul', '', ...asks.map(waits))] : []),
      )
      refocus()
      return stand()
    }
    const { entries, next, hidden } = held
    /** @type {typeof lines} */
    const drawn = new Map()
    /** @type {typeof days} */
    const dated = new Map()
    // The day beside a time is the reader's own, as the time is.
    /** All that stands here in the order of its time: each question before the first sentence that is newer. @type {(Said | Asked)[]} */
    const all = entries.toReversed()
    for (const one of asks) {
      const at = all.findIndex((other) => !('since' in other) && after(other, one.since))
      all.splice(at < 0 ? all.length : at, 0, one)
    }
    for (const [date, own] of Map.groupBy(all, (one) => day('since' in one ? one.since : (one.at ?? one.day)))) {
      const list = own.map((entry) => {
        const from = 'since' in entry ? '' : JSON.stringify([entry, Number(patience(entry)) <= 0])
        const stood = lines.get(entry.place)
        const one = stood?.from === from ? stood : { from, line: 'since' in entry ? waits(entry) : line(entry) }
        // A question grows, and a picture that does not come leaves its name alone.
        if (one !== stood) grows.observe(one.line, { box: 'border-box' })
        drawn.set(entry.place, one)
        return one.line
      })
      const [head, body] = days.get(date) ?? [el('h3', '', date), el('ul', '')]
      fill(body, list)
      dated.set(date, [head, body])
    }
    clearTimeout(ages)
    const soon = entries.map(patience).filter((ms) => ms !== undefined && ms > 0)
    if (soon.length) ages = setTimeout(draw, Math.min(...soon.map(Number)) + 50)
    const order = [...drawn.keys()]
    const last = Math.max(...[...lines.keys()].map((key) => order.indexOf(key)))
    /** What came at the end. */
    const news = lines.size ? order.slice(last + 1) : []
    lines = drawn
    days = dated
    earlier.textContent = digs ? 'Reading…' : failed ? 'No answer. Read again' : 'Earlier'
    earlier.ariaDisabled = String(!!digs)
    fill(log, [...(next ? [earlier] : []), ...(hidden ? [less] : []), ...(days.size ? [...days.values()].flat() : [none])])
    refocus()
    for (const key of unseen) if (!lines.has(key)) unseen.delete(key)
    for (const key of news) unseen.add(key)
    keep()
    if (opens) return stand()
    const first = lines.get(news[0])?.line
    if (!follows || !first) return
    // At the end he sees what comes, but never past its beginning.
    log.scrollTop = Math.max(log.scrollTop, Math.min(log.scrollHeight - log.clientHeight, top(first) - 12))
    look()
  }

  /** @param {Asked} one */
  const waits = ({ place }) => place.parentElement ?? el('li', 'asked', place)

  /** Goes to the oldest question that is open, else to the newest sentence. */
  function stand() {
    const first = asks.find(({ open }) => open)?.place
    log.scrollTop = first ? top(first) : log.scrollHeight
    look()
    // What comes with the first answer moves it once more.
    if (held !== undefined) opens = false
  }

  /** Nothing that was drawn stands any more. */
  function forget() {
    lines = new Map()
    days = new Map()
    tops = []
    clearTimeout(ages)
    unseen.clear()
    sign.hidden = true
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
    // Many new ones may have moved the end meanwhile: then the older ones are asked for again.
    if (answer && held?.next === before) {
      held = { entries: [...held.entries, ...answer.entries], next: answer.next, hidden: held.hidden + answer.hidden }
    }
    draw()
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
    /** A member began or ended a turn, which only changes what stands at a word without an answer. */
    turned: () => void (id && held?.entries.some((one) => one.kind === 'word' && one.stands) && newest.again()),
    /** No text of a talk that may no longer be shown stays in the page. */
    clear() {
      newest.stop()
      digs?.abort()
      digs = id = read = held = undefined
      failed = false
      asks = []
      opens = false
      forget()
      log.replaceChildren()
      foot.replaceChildren()
    },
  }
}
