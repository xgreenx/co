// The card of a task: one screen of tiles, each of which opens over the whole card and goes back. The tile that waits on
// the owner acts in place. Its layout follows its own size, so it stands in any place.

import { behind, dress } from './behind.js'
import { COUNTS, deployments } from './deploys.js'
import { slider } from './glass.js'
import { held } from './held.js'
import { nameOf } from './named.js'
import { crew, everyone, mates } from './team.js'
import { SETTLES, another, called, day, el, ending, linked, moment, prLink, style, swap } from './dom.js'
import { loose, opens } from './needs.js'
import { past } from './past.js'
import { history, plan, reading, said } from './source.js'
import { svg } from './svg.js'
import { talk } from './talk.js'
import { answer, listed, missing, whole } from './waiting.js'

/** @import { Parts, Row, Step, Task } from './answers.js' */
/** @import { buttons } from './press.js' */
/** @import { ways } from './say/ways.js' */
/** @import { Wait } from './waiting.js' */

export { beside } from './beside.js'

// The style comes with the script: a card is never drawn without it.
await Promise.all([style('card.css'), style('say/field.css')])

/** Who has a piece, or what it waits for. @param {Row} row */
const state = ({ owners, free_for, on_hold }) =>
  [...owners.map(nameOf), ...(on_hold ? [`on hold: ${on_hold}`] : []), ...(free_for ? [`free for a ${nameOf(free_for)}`] : [])].join(', ') || 'nobody'

/** Where a task stands, in words. @type {Record<Step, string>} */
const STEPS = {
  intake: 'Just came in',
  triage: 'Being sorted',
  discovery: 'Being looked into',
  clarification: 'Its questions come first',
  planning: 'Being planned',
  execution: 'Being built',
  knowledge: 'Being written up',
  learning: 'Being learned from',
  done: 'Done',
}

/** Who moves next on a pull request, in words. */
const MOVES = { author: 'its author goes on', reviewers: 'waits for its reviewers', merge: 'ready to merge' }

/** So many lines a tile holds at most; a small one shows fewer. */
const SHOWN = 6
/** How long an answered question shows what became of it before the next one comes, ms. */
export const STAYS = 1_600

const ICONS = {
  drop: 'M12 3.5s6.2 6.6 6.2 10.8a6.2 6.2 0 0 1-12.4 0C5.8 10.1 12 3.5 12 3.5zM12 17.2a3 3 0 0 0 3-3',
  back: 'M15 5l-7 7 7 7',
  close: 'M6 6l12 12M18 6L6 18',
  status: 'M12 3.5c3.500 2.300 5 5.500 5 9.500l-2.500 3h-5L7 13c0-4 1.500-7.200 5-9.500zM12 9v.01M9.500 19l-1 2M14.500 19l1 2',
  needs: 'M12 5v8M12 18v.01',
  landed: 'M5 12.500l4.500 4.500L19 7.500',
  decisions: 'M4 6.500A2.500 2.500 0 016.500 4h11A2.500 2.500 0 0120 6.500v7a2.500 2.500 0 01-2.500 2.500H11l-5 4v-4.100M8.500 10l2.500 2.500 4.500-4.500',
  parts: 'M4 5h7v6H4zM13 5h7v6h-7zM4 13h7v6H4zM13 13h7v6h-7z',
  team: 'M9 11a3.500 3.500 0 100-7 3.500 3.500 0 000 7zM2.500 20c.5-4 3-6 6.500-6s6 2 6.500 6M16 4.500a3.500 3.500 0 010 6M18 14.500c2 .8 3.200 2.700 3.500 5.500',
  chat: 'M4 6.500A2.500 2.500 0 016.500 4h11A2.500 2.500 0 0120 6.500v7a2.500 2.500 0 01-2.500 2.500H11l-5 4v-4.100A2.500 2.500 0 014 13.500z',
}
/** @typedef {'status' | 'needs' | 'decisions' | 'parts' | 'team' | 'chat'} Name */
/** @type {Record<Name, string>} */
const TITLES = { status: 'Status', needs: 'Needs you', decisions: 'Your decisions', parts: 'Pieces', team: 'Team', chat: 'Chat' }

/** @param {keyof typeof ICONS} name */
const icon = (name) => svg('svg', { viewBox: '0 0 24 24', 'aria-hidden': 'true' }, svg('path', { d: ICONS[name] }))

/** @param {string} className @param {string} label @param {() => void} press @param {...Node} children */
function button(className, label, press, ...children) {
  const made = el('button', className, ...children)
  made.type = 'button'
  made.ariaLabel = label
  made.addEventListener('click', press)
  return made
}

/** The light that runs around the edge of a tile where something is at work. */
const edge = () => {
  const run = () => el('span', 'edge', el('i', ''))
  const all = el('span', 'runs', el('span', 'soft', run()), run())
  all.ariaHidden = 'true'
  return all
}

/** How much of the task is done, as a ring. */
function ring() {
  const share = svg('circle', { cx: 24, cy: 24, r: 20, pathLength: 100, class: 'share' })
  const words = el('span', '')
  const place = el('div', 'ring', svg('svg', { viewBox: '0 0 48 48', 'aria-hidden': 'true' }, svg('circle', { cx: 24, cy: 24, r: 20 }), share), words)
  return {
    place,
    /** @param {number} part from 0 to 1 */
    fill(part) {
      share.setAttribute('stroke-dasharray', `${part * 100} 100`)
      words.textContent = `${Math.floor(part * 100)}%`
    },
  }
}

/** A tile: its title, what stands on it, and a press on it that opens its page. @param {Name} name @param {(name: Name) => void} open */
function tile(name, open) {
  const opener = button('open', `Open ${TITLES[name]}`, () => open(name))
  const label = el('span', '', TITLES[name])
  const more = el('em', '')
  const body = el('div', 'body')
  const head = el('div', 'what', icon(name), label, more)
  const place = el('section', `tile glass ${name}`, opener, head, body)
  return {
    place,
    opener,
    /** Its sign and its title. @param {keyof typeof ICONS} sign @param {string} title */
    call(sign, title) {
      if (label.textContent === title) return
      label.textContent = title
      head.firstChild?.replaceWith(icon(sign))
    },
    more,
    body,
    /** @param {...(Node | string)} lines */
    fill(...lines) {
      swap(body, el('div', '', ...lines))
    },
  }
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
  /** For how many the names here were read; none while none stand. @type {number | undefined} */
  let stands
  /** @param {HTMLElement} lines */
  const put = (lines) => all.fill(`${of?.done} done`, [lines])
  const reads = reading(async (signal) => {
    const { task, done } = /** @type {NonNullable<typeof of>} */ (of)
    return { done, ...(await plan(task, signal)) }
  }, ({ done, rows }) => {
    const names = rows.filter((row) => row.state === 'done').map((row) => el('li', '', row.label ?? row.id ?? 'A piece not shown here'))
    put(el('ul', 'pieces', ...names))
    stands = done
  }, () => {
    if (stands === undefined) put(el('p', 'quiet', 'The plan has no answer now.'))
  })
  function draw() {
    if (!all.place.open) reads.stop()
    else if (of && stands !== of.done) reads.again()
  }
  all.place.addEventListener('toggle', draw)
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
      if (all.place.open) return void (moved && draw())
      if (!moved) return
      stands = undefined
      all.fill(`${done} done`, done ? [el('p', 'quiet', 'Reading the plan…')] : [])
    },
    clear() {
      reads.stop()
      of = stands = undefined
      all.fill('', [])
    },
  }
}

/** One thing that waits on the owner. @param {ReturnType<typeof buttons>} acts @param {ReturnType<typeof ways>} says @param {HTMLElement} title gets the focus of a button that is gone */
function ask(acts, says, title) {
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
      place.classList.toggle('landed', says.answered(wait))
      swap(act, el('div', '', ...answer(wait), ...(button ?? [...advice, ...(link ? ending(link) : [])]), ...says.wait(wait, 'card')), title)
      all.fill('All about it', [...(n === undefined ? [] : acts.facts(n)), ...whole(wait, parts, [])])
    },
  }
}

/** The tile that waits on the owner: one question at a time, answered where it stands. @param {ReturnType<typeof tile>} one @param {ReturnType<typeof buttons>} acts @param {ReturnType<typeof ways>} says */
function urgent(one, acts, says) {
  one.place.append(edge())
  const what = el('p', 'say')
  const why = el('p', 'why')
  const act = el('div', 'acts')
  one.body.replaceChildren(what, why, act)
  /** @type {Wait[]} */
  let own = []
  /** The key of the one that stands here. @type {string | undefined} */
  let at
  /** @type {ReturnType<typeof setTimeout> | undefined} */
  let next
  /** @param {Wait | undefined} wait */
  const open = (wait) => !!wait && opens(acts, says)(wait)

  /** The next open one takes the place, and no press for a moment. */
  function turn() {
    next = undefined
    const wait = own.find(open)
    if (!wait) return
    const before = at
    at = wait.key
    if (before) {
      if (act.contains(document.activeElement)) one.opener.focus({ preventScroll: true })
      act.inert = true
      setTimeout(() => { act.inert = false }, SETTLES)
      one.body.classList.remove('comes')
      void one.body.offsetWidth
      one.body.classList.add('comes')
    }
    draw()
  }

  function draw() {
    const wait = own.find(({ key }) => key === at)
    if (!wait) return
    const { n, link, recommend } = wait
    const drawn = n === undefined ? undefined : acts.of(n, true, 'card')
    what.textContent = wait.what
    why.textContent = wait.details?.why ?? ''
    const ways = says.wait(wait, 'tile')
    // The button of what is advised says so itself.
    const marked = ways.some((way) => way.querySelector('.advise'))
    const advice = recommend === null || marked || says.answered(wait) ? [] : [el('p', 'advice', `We advise: ${recommend}`)]
    swap(act, el('div', '', ...(drawn ?? [...advice, ...(link ? ending(link) : []), ...ways])), one.opener)
    const more = own.filter((other) => other !== wait && open(other)).length
    one.more.textContent = more ? `${more} more` : ''
    one.place.classList.toggle('landed', !open(wait))
    if (open(wait)) one.call('needs', TITLES.needs)
    else one.call('landed', says.answered(wait) ? 'Answered' : 'You pressed')
  }

  return {
    /** How many are still open. */
    left: () => own.filter(open).length,
    /** @param {Wait[]} waits */
    show(waits) {
      own = waits
      one.place.hidden = !own.length
      const here = own.find(({ key }) => key === at)
      if (!here) {
        clearTimeout(next)
        turn()
        // All of them were pressed before the card opened.
        if (!own.some(({ key }) => key === at)) at = own[0]?.key
      } else if (open(here)) {
        // It may be open again: he changes his answer.
        clearTimeout(next)
        next = undefined
      } else if (own.some(open)) next ??= setTimeout(turn, STAYS)
      draw()
    },
    clear() {
      clearTimeout(next)
      next = at = undefined
      own = []
      act.inert = false
      one.body.classList.remove('comes')
    },
  }
}

/** The questions under each other, each in full. @param {ReturnType<typeof buttons>} acts @param {ReturnType<typeof ways>} says @param {HTMLElement} title gets the focus of a button that is gone */
function questions(acts, says, title) {
  const place = el('div', 'asks')
  const each = asks(acts, says, title)
  return {
    place,
    /** @param {Wait[]} own @param {Parts} parts */
    show(own, parts) {
      const now = each.show(own, parts).map((one) => one.place)
      for (const old of [...place.children]) if (!now.some((one) => one === old)) old.remove()
      now.forEach((one, i) => {
        if (place.children[i] !== one) place.insertBefore(one, place.children[i] ?? null)
      })
    },
    clear() {
      each.clear()
      place.replaceChildren()
    },
  }
}

/** What waits on the owner, each with a place of its own that stays while it is drawn anew. @param {ReturnType<typeof buttons>} acts @param {ReturnType<typeof ways>} says @param {HTMLElement} title gets the focus of a button that is gone */
function asks(acts, says, title) {
  /** Each that waits, by its key. @type {Map<string, ReturnType<typeof ask>>} */
  let all = new Map()
  const open = opens(acts, says)
  return {
    /** @param {Wait[]} own @param {Parts} parts */
    show(own, parts) {
      all = new Map(own.map((wait) => [wait.key, all.get(wait.key) ?? ask(acts, says, title)]))
      return own.map((wait) => {
        const one = /** @type {ReturnType<typeof ask>} */ (all.get(wait.key))
        one.fill(wait, parts)
        return { place: one.place, since: wait.since, open: open(wait) }
      })
    },
    clear() {
      all = new Map()
    },
  }
}

/**
 * The card of what waits without a task: its questions under each other.
 * @param {HTMLElement} place
 * @param {ReturnType<typeof buttons>} acts
 * @param {ReturnType<typeof ways>} says
 * @param {() => void} close
 */
export function rest(place, acts, says, close) {
  const title = el('h2', '', 'Without a task')
  title.id = 'card-title'
  title.tabIndex = -1
  const all = questions(acts, says, title)
  const note = el('p', 'quiet')
  const head = el('div', 'head', title, button('round glass', 'Close', close, icon('close')))
  const deck = el('article', 'deck', el('section', 'page glass needs', head, el('div', 'inside', all.place, note)))
  dress(deck)
  place.replaceChildren(deck)
  return {
    /** @param {Parts} parts */
    show(parts) {
      all.show(listed(parts.waits).filter(loose(parts)), parts)
      note.textContent = missing(parts.waits).join(' ')
    },
    clear: () => place.replaceChildren(),
  }
}

/** The one talk of every card, so that what was typed is there again when a card is. @type {ReturnType<typeof talk> | undefined} */
let spoken

/**
 * @param {HTMLElement} place
 * @param {ReturnType<typeof buttons>} acts
 * @param {ReturnType<typeof ways>} says
 * @param {() => void} close
 */
export function card(place, acts, says, close) {
  const title = el('h2', '')
  title.id = 'card-title'
  title.tabIndex = -1
  const share = ring()
  const sub = el('p', 'quiet')
  const top = el('div', 'top', share.place, el('div', '', title, sub), button('round glass', 'Close', close, icon('close')))

  const status = tile('status', open)
  const needs = tile('needs', open)
  const decisions = tile('decisions', open)
  const pieces = tile('parts', open)
  const team = tile('team', open)
  const now = el('b', 'now')
  const aim = el('p', 'aim')
  const doing = el('ul', 'some')
  status.body.append(now, aim, doing)
  const steps = el('div', 'steps')
  status.body.append(steps)
  const work = edge()
  status.place.append(work)
  const mark = el('span', 'mark')
  const firm = slider()
  firm.hidden = true
  /** Whether the slider was open. */
  const fold = () => {
    const was = !firm.hidden
    firm.hidden = true
    drop.ariaExpanded = 'false'
    return was
  }
  const drop = button('drop glass', 'Glass', () => {
    if (fold()) return
    firm.hidden = false
    drop.ariaExpanded = 'true'
    firm.querySelector('input')?.focus()
  }, icon('drop'))
  drop.ariaExpanded = 'false'
  const chat = button('bubble glass', 'Chat', () => open('chat'), icon('chat'), mark)
  const unread = el('p', 'tile glass unread', 'What waits on you has no answer now.')
  const home = el('div', 'home', top, ...[status, needs, decisions, pieces, team].map((one) => one.place), unread)
  const first = urgent(needs, acts, says)

  const back = button('round glass', 'Back', shut, icon('back'))
  const asking = questions(acts, says, back)
  const asked = asks(acts, says, back)
  const goal = el('p', 'goal')
  const rules = el('div', 'rules')
  const runs = part('Deployments', 'deploys')
  const holds = part('What holds it up', 'holds')
  const turns = el('div', '')
  const prs = part('Pull requests', 'prs')
  const decided = el('ul', 'decided')
  const rows = part('Open', 'rows')
  /** Says that more of the pieces is on its way, on a line that is there anyway. */
  const reading = el('small', 'quiet')
  reading.role = 'status'
  rows.place.querySelector('h3')?.append(reading)
  const done = finished()
  const people = el('ul', 'mates')
  const words = (spoken ??= talk(says.send))
  let drawTeam = () => {}
  /** Counts the team's minutes on while the card is open. @type {ReturnType<typeof setInterval> | undefined} */
  let minutes
  /** Since when each row is taken. @type {Map<string | null, string | null>} */
  let since = new Map()
  /** All that the label of each row says. @type {Map<string | null, string | null>} */
  let texts = new Map()
  /** The rows that are open to be read. @type {Set<string | null>} */
  const unfolded = new Set()
  let drawPieces = () => {}
  const takes = held(plan, ({ rows }) => {
    since = new Map(rows.map((row) => [row.id, row.taken]))
    texts = new Map(rows.map((row) => [row.id, row.text]))
    reading.textContent = ''
    drawTeam()
    drawPieces()
  }, () => {
    if (!texts.size) reading.textContent = 'What each one says has no answer now.'
  })
  let drawDeploys = () => {}
  const deploys = deployments(() => drawDeploys())
  const before = past(history)
  /** What each page holds. @type {Record<Name, HTMLElement[]>} */
  const inside = {
    status: [goal, rules, runs.place, holds.place, prs.place, turns, before.place],
    needs: [asking.place],
    decisions: [decided],
    parts: [rows.place, done.place],
    team: [people],
    chat: [words.place],
  }
  const name = el('h3', '')
  const body = el('div', 'inside')
  const page = el('section', 'page glass', el('div', 'head', back, name), body)
  page.hidden = true
  const planet = behind(() => deck)
  const deck = el('article', 'deck', planet.place, home, page, drop, chat, firm)
  // A touch beside the slider closes it.
  deck.addEventListener('pointerdown', ({ target }) => {
    if (target instanceof Node && !firm.contains(target) && !drop.contains(target)) fold()
  })
  place.replaceChildren(deck)

  /** The page that is open. @type {Name | undefined} */
  let at
  /** @type {string | undefined} */
  let id

  /** @param {Name} which */
  function open(which) {
    at = which
    const from = which === 'chat' ? chat : { status, needs, decisions, parts: pieces, team }[which].place
    const [box, whole] = [from.getBoundingClientRect(), home.getBoundingClientRect()]
    page.style.transformOrigin = `${box.x + box.width / 2 - whole.x}px ${box.y + box.height / 2 - whole.y}px`
    page.className = `page glass ${which}`
    name.textContent = TITLES[which]
    body.replaceChildren(...inside[which])
    page.hidden = false
    home.inert = drop.hidden = true
    fold()
    chat.hidden = which === 'chat'
    body.scrollTop = 0
    if (which === 'chat') words.opened()
    if (which === 'status' && id) before.show(id)
    back.focus({ preventScroll: true })
  }

  /** Goes back to the tiles; whether a page was open. */
  function shut() {
    if (!at) return false
    const from = at === 'chat' ? chat : { status, needs, decisions, parts: pieces, team }[at].opener
    at = undefined
    page.hidden = true
    home.inert = drop.hidden = chat.hidden = false
    // The tile of an answered question may be gone.
    ;(from.checkVisibility() ? from : title).focus({ preventScroll: true })
    return true
  }

  /** @param {Task} task @param {Parts} parts */
  function show(task, parts) {
    const { waits, members } = parts
    if (task.id !== id) {
      id = task.id
      another()
      planet.show(task.id)
      asking.clear()
      asked.clear()
      first.clear()
      unfolded.clear()
      shut()
    }
    title.textContent = called(task)
    goal.textContent = task.goal
    goal.hidden = !task.goal
    share.place.hidden = !task.filled
    sub.textContent = task.filled ? `${task.filled.done} of ${task.filled.all} pieces done` : ''
    if (task.filled) share.fill(task.filled.done / task.filled.all)

    const own = listed(waits).filter((wait) => wait.task === task.id)
    const on = [...new Set(task.rows.flatMap((row) => row.owners))]
    const busy = new Set(on.filter((name) => members?.members.find((member) => member.name === name)?.state === 'working'))
    const working = !task.paused && busy.size > 0
    first.show(own)
    const left = first.left()
    deploys.show(task.id)
    const holding = task.blockers.find((blocker) => blocker.to && !own.some((wait) => wait.key === `${task.id}-${blocker.id}`))?.to
    drawDeploys = () => {
      const goes = deploys.now()
      now.textContent = goes ? goes.name : task.paused ? 'Paused' : working ? 'In work' : left ? 'Waits for you' : 'Nobody at work on it'
      aim.textContent = goes ? (goes.title === goes.name ? '' : goes.title) : [STEPS[task.step], ...(holding ? [`waits for ${nameOf(holding)}`] : [])].join(', ')
      aim.hidden = !aim.textContent
      status.more.textContent = goes?.place ?? ''
      work.hidden = goes ? goes.waits : !working
      doing.hidden = !!goes
      swap(steps, el('div', '', ...(goes ? [goes.road] : [])))
      runs.fill(deploys.all())
    }
    drawDeploys()
    const underWay = task.rows.filter((row) => row.owners.some((owner) => busy.has(owner)))
    /** @param {Row} row */
    const pieceName = (row) => row.label ?? row.id ?? 'A piece not shown here'
    swap(doing, el('ul', '', ...(working ? underWay : []).slice(0, SHOWN).map((row) => el('li', '', el('span', '', pieceName(row)), el('small', '', row.owners.map(nameOf).join(', '))))))

    swap(rules, el('div', '',
      ...(task.paused ? [el('p', '', `Paused since ${moment(task.paused)}: nothing new starts in it.`)] : []),
      ...(task.merges_without_owner ? [] : [el('p', '', 'Each of its requests waits for your yes.')]),
    ))
    swap(turns, el('div', '', says.task(task, parts)), back)
    mark.textContent = left ? `${left}` : ''
    mark.hidden = !left
    chat.ariaLabel = left ? `Chat, ${left} ${left === 1 ? 'question waits' : 'questions wait'} on you` : 'Chat'
    unread.hidden = waits !== null
    home.classList.toggle('calm', !own.length && waits !== null)
    asking.show(own, parts)
    // The last question was answered elsewhere while its page was open.
    if (at === 'needs' && !own.length) shut()

    team.more.textContent = on.length ? `${on.length}` : ''
    // Another plan may have pieces of the same names.
    if (takes.show(task.id)) {
      since = texts = new Map()
      reading.textContent = 'Reading what each one says…'
    }
    minutes ??= setInterval(() => drawTeam(), COUNTS)
    drawTeam = () => {
      const all = mates(task, parts, since)
      team.fill(crew(all, parts))
      swap(people, everyone(all, parts))
    }
    drawTeam()

    pieces.fill(el('p', '', el('b', '', `${task.rows.length}`), ' open'), el('p', 'quiet', `${task.filled?.done ?? 0} done`))
    drawPieces = () => rows.fill(task.rows.length ? [el('ul', 'pieces', ...task.rows.map((row) => el('li', '', piece(row), el('span', 'quiet', state(row)))))] : [])
    /** The name of a piece with the sentence on it; behind a press all that the plan says. @param {Row} row */
    const piece = (row) => {
      const name = [el('span', '', pieceName(row)), ...(row.says ? [el('small', '', row.says)] : [])]
      const text = texts.get(row.id)
      if (!text || text.length <= pieceName(row).length + (row.says?.length ?? 0) + 2) return el('div', '', ...name)
      const all = el('details', '', el('summary', '', el('div', '', ...name)), el('p', '', text))
      all.open = unfolded.has(row.id)
      all.addEventListener('toggle', () => (all.open ? unfolded.add(row.id) : unfolded.delete(row.id)))
      return all
    }
    drawPieces()
    done.show(task.id, task.filled?.done ?? 0)
    // Those on the owner stand on their own page, in full.
    const others = task.blockers
      .filter((blocker) => !own.some((wait) => wait.key === `${task.id}-${blocker.id}`))
      .map(({ id, what, to }) => el('li', '', el('span', '', what ?? id ?? 'Not shown here'), el('span', 'quiet', to ? `waits for ${nameOf(to)}` : '')))
    holds.fill(others.length ? [el('ul', 'pieces', ...others)] : [])
    prs.fill(task.prs.map((pr) => el('p', '', prLink(pr), el('span', 'quiet', ` ${MOVES[pr.move]}`))))

    const taken = () => task.decisions.map((d) => el('li', '', el('span', '', d.text ?? `${d.id}, not shown here`), el('time', '', day(d.day))))
    decisions.more.textContent = task.decisions.length ? `${task.decisions.length}` : ''
    decisions.fill(task.decisions.length ? el('ul', 'some', ...taken().slice(0, SHOWN)) : el('p', 'quiet', 'None yet'))
    swap(decided, el('ul', '', ...(task.decisions.length ? taken() : [el('li', 'quiet', 'None yet')])))
    words.show(task.id, (before, signal) => said(task.id, before, signal), (text) => ({ says: 'about', task: task.id, text }), asked.show(own, parts))
  }

  return {
    show,
    /** Reads what was said since. */
    again() {
      words.again()
      takes.again()
    },
    /** A member began or ended a turn, maybe the one in which it does what the talk asks. */
    turned: words.turned,
    /** Reads its deployments anew. */
    deployed: deploys.again,
    /** Closes what is open over the tiles; whether anything was. */
    back: () => fold() || shut(),
    /** Opens what waits on the owner, where something does. */
    needs() {
      if (first.left()) open('needs')
    },
    /** Whether a page of it is open. */
    reads: () => !!at,
    /** No text of a task that may no longer be shown stays in the page. */
    clear() {
      first.clear()
      done.clear()
      words.clear()
      deploys.clear()
      takes.clear()
      before.clear()
      clearInterval(minutes)
      minutes = undefined
      place.replaceChildren()
    },
  }
}
