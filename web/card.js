// The card of a task: what it is for and how far it is, what waits on the owner with its button, who is on it, what is
// left, what was decided and what was said. Its layout follows its own width, so it stands in any place.

import { called, day, el, ending, linked, moment, prLink, swap } from './dom.js'
import { plan, said } from './source.js'
import { talk } from './talk.js'
import { waiting, whole } from './waiting.js'

/** @import { Member, Parts, Row, Task } from './answers.js' */
/** @import { buttons } from './press.js' */
/** @import { Wait } from './waiting.js' */

/** Who has a piece, or what it waits for. @param {Row} row */
const state = ({ owners, free_for, on_hold }) =>
  [...owners, ...(on_hold ? [`on hold: ${on_hold}`] : []), ...(free_for ? [`free for a ${free_for}`] : [])].join(', ') || 'nobody'

/** Who moves next on a pull request, in words. */
const MOVES = { author: 'its author goes on', reviewers: 'waits for its reviewers', merge: 'ready to merge' }

/** What a member does, in words. */
const STATES = {
  working: 'at work',
  idle: 'at rest',
  headless: 'wakes for messages',
  down: 'not running',
  off: 'held by its limits',
}

/** So many decisions stand open; the older ones are a click away. */
const SHOWN = 3

/**
 * @param {string} name
 * @param {Member | undefined} member
 */
function person(name, member) {
  const now = member ? `${STATES[member.state]}${member.since ? ` since ${moment(member.since)}` : ''}` : ''
  return el('li', '', el('span', '', name), el('span', 'quiet', now))
}

/** A part under its title, which is gone while nothing stands in it. @param {string} title @param {string} name */
function part(title, name) {
  const body = el('div', '')
  const place = el('section', name, el('h3', '', title), body)
  return {
    place,
    /** @param {HTMLElement[]} lines */
    fill(lines) {
      place.hidden = !lines.length
      swap(body, el('div', '', ...lines))
    },
  }
}

/** Lines behind a click, which stay open when they change. */
function fold() {
  const title = el('summary', '')
  const body = el('div', '')
  const place = el('details', '', title, body)
  return {
    place,
    /** @param {string} words @param {HTMLElement[]} lines */
    fill(words, lines) {
      place.hidden = !lines.length
      title.textContent = words
      swap(body, el('div', '', ...lines), title)
    },
  }
}

/** The pieces that are done, read once the fold is open. */
function finished() {
  const all = fold()
  /** Whose they are, and how many. @type {{ task: string, done: number } | undefined} */
  let of
  /** The names that stand here, by what they were read for. */
  let stands = ''
  /** @type {AbortController | undefined} */
  let reads
  async function draw() {
    if (!of || !all.place.open) return
    const { task, done } = of
    const key = `${task} ${done}`
    if (stands === key) return
    reads?.abort()
    const { signal } = (reads = new AbortController())
    /** @param {HTMLElement} lines */
    const put = (lines) => signal.aborted || all.fill(`${done} done`, [lines])
    try {
      const { rows } = await plan(task, signal)
      const names = rows.filter((row) => row.state === 'done').map((row) => el('li', '', row.label ?? row.id ?? 'A piece not shown here'))
      put(el('ul', 'pieces', ...names))
      if (!signal.aborted) stands = key
    } catch {
      put(el('p', 'quiet', 'The plan has no answer now.'))
    }
  }
  all.place.addEventListener('toggle', () => void draw())
  return {
    place: all.place,
    /** @param {string} task @param {number} done */
    show(task, done) {
      if (of?.task !== task) {
        this.clear()
        all.place.open = false
      }
      const moved = of?.done !== done
      of = { task, done }
      if (all.place.open) return void draw()
      if (!moved) return
      stands = ''
      all.fill(`${done} done`, done ? [el('p', 'quiet', 'Reading the plan…')] : [])
    },
    clear() {
      reads?.abort()
      of = undefined
      stands = ''
      all.fill('', [])
    },
  }
}

/** One thing that waits on the owner. @param {ReturnType<typeof buttons>} acts @param {HTMLElement} title gets the focus of a button that is gone */
function ask(acts, title) {
  const what = el('h4', 'what')
  const why = el('p', '')
  const act = el('div', '')
  const all = fold()
  const place = el('section', 'ask', what, why, act, all.place)
  let read = false
  return {
    place,
    /** @param {Wait} wait @param {Parts} parts */
    fill(wait, parts) {
      const { n, details, link, recommend } = wait
      what.textContent = wait.what
      why.hidden = !details
      swap(why, el('p', '', ...linked(details?.why ?? '')))
      const button = n === undefined ? undefined : acts.of(n, read, 'card')
      read = true
      const advice = recommend === null || button ? [] : [el('p', '', `We advise: ${recommend}`)]
      swap(act, el('div', '', ...(button ?? [...advice, ...(link ? ending(link) : [])])), title)
      all.fill('All about it', [...(n === undefined ? [] : acts.facts(n)), ...whole(wait, parts, [])])
    },
  }
}

/**
 * @param {HTMLElement} place
 * @param {ReturnType<typeof buttons>} acts
 * @param {() => void} close
 */
export function card(place, acts, close) {
  const title = el('h2', '')
  title.id = 'card-title'
  title.tabIndex = -1
  const shut = el('button', 'button', 'Close')
  shut.type = 'button'
  shut.addEventListener('click', close)
  const goal = el('p', 'quiet')
  const now = el('b', 'state')
  const share = el('span', 'quiet')
  const bar = el('div', 'bar', el('i', ''))
  const far = el('div', 'far', now, bar, share)
  const unread = el('p', 'quiet', 'What waits on you has no answer now.')
  const needs = el('section', 'needs', el('h3', '', 'Needs you'))
  const people = part('On it', 'people')
  const rows = part('Open pieces', 'rows')
  const done = finished()
  rows.place.append(done.place)
  const holds = part('What holds it up', 'holds')
  const prs = part('Pull requests', 'prs')
  const decided = part('Your decisions', 'decided')
  const older = fold()
  decided.place.append(older.place)
  const words = talk()
  const inside = el(
    'div',
    'inside',
    el('div', 'top', el('div', 'head', title, shut), goal, far),
    unread,
    needs,
    ...[people, rows, holds, prs, decided].map((one) => one.place),
    words.place,
  )
  place.replaceChildren(el('article', 'widget', inside))

  /** Each that waits, by its key. @type {Map<string, ReturnType<typeof ask>>} */
  let asks = new Map()
  /** @type {string | undefined} */
  let id

  /** @param {Task} task @param {Parts} parts */
  function show(task, parts) {
    const { waits, members } = parts
    if (task.id !== id) {
      id = task.id
      asks = new Map()
      older.place.open = false
    }
    title.textContent = called(task)
    goal.textContent = task.goal
    goal.hidden = !task.goal

    const own = waiting(waits).filter((wait) => wait.task === task.id)
    const on = [...new Set(task.rows.flatMap((row) => row.owners))]
    const who = on.map((name) => ({ name, member: members?.members.find((member) => member.name === name) }))
    const [stand, says] = own.length
      ? ['asks', 'Waits for you']
      : task.paused
        ? ['', 'Paused']
        : who.some(({ member }) => member?.state === 'working')
          ? ['works', 'In work']
          : ['', 'Nobody at work on it']
    now.className = `state ${stand}`
    now.textContent = says
    bar.hidden = share.hidden = !task.filled
    if (task.filled) {
      const { done, all } = task.filled
      bar.style.setProperty('--p', `${done / all}`)
      share.textContent = `${done} of ${all} pieces done`
    }

    unread.hidden = waits !== null
    needs.hidden = !own.length
    const fresh = new Map(own.map((wait) => [wait.key, asks.get(wait.key) ?? ask(acts, title)]))
    for (const [key, one] of asks) if (!fresh.has(key)) one.place.remove()
    asks = fresh
    own.forEach((wait, i) => {
      const one = /** @type {ReturnType<typeof ask>} */ (asks.get(wait.key))
      one.fill(wait, parts)
      // The title stands first.
      if (needs.children[i + 1] !== one.place) needs.insertBefore(one.place, needs.children[i + 1] ?? null)
    })

    people.fill(on.length ? [el('ul', 'pieces', ...who.map(({ name, member }) => person(name, member)))] : [])
    const lines = task.rows.map((row) => el('li', '', el('span', '', row.label ?? row.id ?? 'A piece not shown here'), el('span', 'quiet', state(row))))
    rows.fill(lines.length ? [el('ul', 'pieces', ...lines)] : [])
    done.show(task.id, task.filled?.done ?? 0)
    rows.place.hidden &&= !task.filled?.done
    // Those on the owner stand above, in full.
    const others = task.blockers
      .filter((blocker) => !own.some((wait) => wait.key === `${task.id}-${blocker.id}`))
      .map(({ id, what, to }) => el('li', '', el('span', '', what ?? id ?? 'Not shown here'), el('span', 'quiet', to ? `waits for ${to}` : '')))
    holds.fill(others.length ? [el('ul', 'pieces', ...others)] : [])
    prs.fill(task.prs.map((pr) => el('p', '', prLink(pr), el('span', 'quiet', ` ${MOVES[pr.move]}`))))
    const decisions = task.decisions.map((d) => el('li', '', el('span', '', day(d.day)), el('span', '', d.text ?? `${d.id}, not shown here`)))
    const rest = decisions.slice(SHOWN)
    decided.fill(decisions.length ? [el('ul', '', ...decisions.slice(0, SHOWN))] : [])
    older.fill(`${rest.length} earlier`, rest.length ? [el('ul', '', ...rest)] : [])
    words.show(task.id, (before, signal) => said(task.id, before, signal))
  }

  return {
    show,
    /** Reads what was said since. */
    again: words.again,
    /** No text of a task that may no longer be shown stays in the page. */
    clear() {
      done.clear()
      words.clear()
      place.replaceChildren()
    },
  }
}
