// The page: it holds the answers, reads again what changed, and shows what the address names.

import { fill } from './card.js'
import { clock, el } from './dom.js'
import { priorities } from './priorities.js'
import { bubbles } from './shapes/bubbles.js'
import { follow, lately, read } from './source.js'
import { ring } from './src/ring/ring.js'
import { waiting } from './waiting.js'
import { waits as waitsPage } from './waits.js'

/** @import { Marks, Parts } from './answers.js' */

/** Each part, its route and the marks that move with it; the first is read first. */
const PARTS = /** @type {const} */ ([
  ['waits', 'page.waits', ['waits']],
  ['tasks', 'page.tasks', ['store', 'prs']],
  ['members', 'page.members', ['staff']],
  ['traffic', 'msg.traffic', ['mail']],
])
/** The wait after a lost connection, which nothing announces the end of. */
const AGAIN_MS = 5_000

/** @param {string} id */
const byId = (id) => /** @type {HTMLElement} */ (document.getElementById(id))
const card = /** @type {HTMLDialogElement} */ (byId('card'))
const shape = bubbles(byId('shape'), open)
const list = waitsPage(byId('waits'))
const ranks = priorities(byId('priorities'), open)
const together = ring(byId('ring'), open)

/** Each view's place and its link; the address names it, and the first where it names none. */
const VIEWS = /** @type {const} */ ([
  ['shape', 'to-tasks'],
  ['waits', 'to-waits'],
  ['priorities', 'to-priorities'],
  ['ring', 'to-ring'],
])
/** @type {string} */
let view = 'shape'

/** @type {Parts} */
let parts = {}
/** @type {Marks | undefined} */
let marks

function draw() {
  const { waits } = parts
  const all = waiting(waits).length + (waits?.hidden ?? 0)
  byId('count').replaceChildren(
    ...(waits
      ? [el('b', '', `${all}`), all === 1 ? 'thing waits on you' : 'things wait on you']
      : waits === null
        ? ['What waits on you has no answer now']
        : []),
    ...(waits?.hidden ? [el('small', 'quiet', `${waits.hidden} of them not shown here`)] : []),
  )
  const [first] = waiting(waits)
  const link = /** @type {HTMLAnchorElement} */ (byId('first'))
  link.href = first ? `#waits/${first.key}` : ''
  link.replaceChildren(...(first ? [el('small', '', `1 of ${all}`), el('strong', '', first.what)] : []))
  shape.update(parts)
  list.update(parts, named())
  ranks.update(parts)
  together.update(parts)
  drawView()
  drawCard()
}

/** The question that the address names. */
const named = () => location.hash.match(/^#waits\/(.+)$/)?.[1]

/** Shows the view that the address names; a card opens over the view that stands. */
function drawView() {
  const name = location.hash.slice(1).split('/')[0]
  if (name !== 'task') view = VIEWS.find(([place]) => place === name)?.[0] ?? 'shape'
  for (const [place, link] of VIEWS) {
    byId(place).hidden = place !== view
    byId(link).ariaCurrent = place === view ? 'page' : null
  }
  byId('first').hidden = view !== 'shape' || !waiting(parts.waits).length
}

function drawCard() {
  const id = location.hash.match(/^#task\/(.+)$/)?.[1]
  const task = parts.tasks?.find((one) => one.id === id)
  if (!task) {
    card.close()
    // No text of a task that may no longer be shown stays in the page.
    return card.replaceChildren()
  }
  // A new answer must not take the keyboard's place away: the card's one button gets it back.
  const focused = card.contains(document.activeElement) && document.activeElement !== card
  fill(card, task, parts, close)
  if (!card.open) card.showModal()
  else if (focused) card.querySelector('button')?.focus({ preventScroll: true })
}

/** @param {string} task */
function open(task) {
  history.pushState({ card: true }, '', `#task/${task}`)
  drawCard()
}

/** Closes the card as "back" does, or in place when the page was opened at it. */
function close() {
  if (history.state?.card) return history.back()
  history.replaceState(null, '', location.pathname)
  drawCard()
}

card.addEventListener('cancel', (event) => {
  event.preventDefault()
  close()
})
card.addEventListener('click', (event) => event.target === card && close())
addEventListener('popstate', () => {
  drawView()
  drawCard()
  const key = named()
  if (key) list.show(key)
})

/** @param {AbortSignal} signal */
async function live(signal) {
  while (!signal.aborted) {
    try {
      const next = await follow(marks, signal)
      const held = marks
      if (held && (held.started !== next.started || held.unnamed !== next.unnamed)) {
        // What may be shown has changed: nothing read before stays.
        parts = {}
        marks = undefined
        draw()
      }
      const moved = PARTS.filter(
        ([part, , on]) => parts[part] == null || on.some((mark) => marks?.[mark] !== next[mark]),
      )
      await Promise.all(
        moved.map(async ([part, route]) => {
          const answer = await (part === 'traffic' ? lately(signal) : read(route, signal)).catch(() => null)
          signal.throwIfAborted()
          parts = { ...parts, [part]: answer }
          draw()
        }),
      )
      marks = next
      byId('read').textContent = `Read at ${clock(new Date())}`
    } catch {
      if (signal.aborted) return
      byId('read').textContent = 'No connection. Trying again.'
      await new Promise((again) => setTimeout(again, AGAIN_MS))
    }
  }
}

/** @type {AbortController | undefined} */
let running
function visible() {
  running?.abort()
  running = undefined
  if (document.hidden) return
  running = new AbortController()
  void live(running.signal)
}
document.addEventListener('visibilitychange', visible)
draw()
visible()
