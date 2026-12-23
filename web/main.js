// The page: it holds the answers, reads again what changed, and shows what the address names.

import { fill } from './card.js'
import { clock, el } from './dom.js'
import { map } from './map/map.js'
import { buttons } from './press.js'
import { priorities } from './priorities.js'
import { ring } from './ring/ring.js'
import { roles } from './roles.js'
import { follow, lately, press, read } from './source.js'
import { versions } from './versions.js'
import { waiting } from './waiting.js'
import { waits as waitsPage } from './waits.js'

/** @import { Life, Marks, Parts, Press } from './answers.js' */

/** Each part, its route and the marks that move with it; the first is read first. */
const PARTS = /** @type {const} */ ([
  ['waits', 'page.waits', ['waits', 'store']],
  ['tasks', 'page.tasks', ['store', 'prs']],
  ['members', 'page.members', ['staff']],
  ['traffic', 'msg.traffic', ['mail']],
])
/** What a shape that shows the members reads besides, each with its mark. */
const LIFE = /** @type {const} */ ([
  ['day', 'page.day', 'store'],
  ['moves', 'msg.traffic', 'mail'],
])
/** So far back it asks: nothing older is played. */
const LIFE_MS = 60_000
/** The wait after a lost connection, which nothing announces the end of. */
const AGAIN_MS = 5_000
/** How long the list may take after a press without an answer. */
const LOOK_MS = 10_000

/** @param {string} id */
const byId = (id) => /** @type {HTMLElement} */ (document.getElementById(id))
const card = /** @type {HTMLDialogElement} */ (byId('card'))
let shape = map(byId('shape'), open)
/** Reads anew what waits. An old list would say that a press did not start, so without an answer none stays. */
const look = () =>
  take('waits', 'page.waits', AbortSignal.timeout(LOOK_MS)).catch(() => {
    old = began
    parts = { ...parts, waits: null }
    draw()
  })
/** How many reads began, and the last of them that is too old to be drawn. */
let began = 0
let old = 0
/** Sends a press. A read that began before its answer may not know of it. @param {Press} sent */
const send = (sent) =>
  press(sent).finally(() => {
    old = began
  })
const acts = buttons(send, look, draw)
const list = waitsPage(byId('waits'), acts)
const ranks = priorities(byId('priorities'), open)
const together = ring(byId('ring'), open)
const pins = versions(byId('versions'))
const setups = roles(byId('roles'))

/** Each view's place and its link; the address names it, and the first where it names none. */
const VIEWS = /** @type {const} */ ([
  ['shape', 'to-tasks'],
  ['waits', 'to-waits'],
  ['priorities', 'to-priorities'],
  ['ring', 'to-ring'],
  ['versions', 'to-versions'],
  ['roles', 'to-roles'],
])
/** @type {string} */
let view = 'shape'

/** @type {Parts} */
let parts = {}
/** @type {Marks | undefined} */
let marks
/** @type {Life} */
let life = {}
/** @type {string | undefined} */
let role

function draw() {
  const { waits } = parts
  const all = waiting(waits).length + (waits?.hidden ?? 0)
  const unread = parts.tasks?.unread ?? 0
  byId('unread').textContent = unread ? `${unread} ${unread === 1 ? 'task' : 'tasks'} not read whole` : ''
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
  acts.update(waits?.items ?? [])
  list.update(parts, named())
  ranks.update(parts)
  together.update(parts)
  pins.update(parts)
  drawRole()
  drawView()
  drawCard()
}

/** Draws the role that the address names; a card over it leaves it. */
function drawRole() {
  const name = location.hash.match(/^#roles\/(.+)$/)?.[1]
  if (!location.hash.startsWith('#task/')) role = name
  setups.update(parts, role)
}

/** The button between the flat map and the space. */
const depth = byId('depth')
/** Where the choice between them is kept. */
const CHOICE = 'shape'
/** The canvas whose 3D the browser took away. @type {HTMLCanvasElement | undefined} */
let taken
/** Whether this browser draws in 3D. */
const deep = !!document.createElement('canvas').getContext('webgl2')

/** @param {'map' | 'space'} name */
async function choose(name) {
  taken = undefined
  const next = name === 'space' ? await import('./space/space.js').catch(() => null) : null
  shape.close()
  try {
    if (name === 'space' && !next) throw new Error('the space did not load')
    shape = next ? next.space(byId('shape'), open, stand) : map(byId('shape'), open)
  } catch {
    return flat()
  }
  depth.textContent = next ? 'Flat map' : 'In 3D'
  shape.update(parts)
  if (running) void takeLife(running.signal)
}

/** Where 3D fails, the flat map stands in. */
function flat() {
  shape.close()
  shape = map(byId('shape'), open)
  depth.textContent = 'In 3D'
  shape.update(parts)
}

/** The flat map stands in until the browser gives the space its 3D back. @param {HTMLCanvasElement} canvas */
function stand(canvas) {
  taken = canvas
  canvas.addEventListener('webglcontextrestored', () => { if (taken === canvas) void choose('space') }, { once: true })
  flat()
}

depth.textContent = 'In 3D'
depth.addEventListener('click', () => {
  const name = depth.textContent === 'In 3D' ? 'space' : 'map'
  localStorage.setItem(CHOICE, name)
  void choose(name)
})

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
  depth.hidden = view !== 'shape' || !deep
  byId('first').hidden = view !== 'shape' || !waiting(parts.waits).length
}

function drawCard() {
  const id = location.hash.match(/^#task\/(.+)$/)?.[1]
  const task = parts.tasks?.tasks.find((one) => one.id === id)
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
  drawRole()
  readOpened()
  drawCard()
  const key = named()
  if (key) list.show(key)
})

/**
 * Reads a part and draws it. What waits is read again when a newer read was drawn or a press was answered meanwhile.
 * @param {keyof Parts} part
 * @param {string} route
 * @param {AbortSignal} signal
 */
async function take(part, route, signal) {
  const mine = ++began
  const answer = await (part === 'traffic' ? lately(signal) : read(route, signal)).catch(() => null)
  signal.throwIfAborted()
  if (part === 'waits') {
    if (mine <= old) return take(part, route, signal)
    old = mine
  }
  parts = { ...parts, [part]: answer }
  draw()
}

/** The last ask for what the members do. @type {AbortController | undefined} */
let asking

/**
 * Reads what the members do, where the shape shows it. A new ask ends the one before.
 * @param {AbortSignal} signal
 * @param {(mark: keyof Marks) => boolean} [moved]
 */
async function takeLife(signal, moved = () => true) {
  const asks = LIFE.filter(([part, , mark]) => shape.live && (life[part] == null || moved(mark)))
  if (!asks.length) return
  asking?.abort()
  asking = new AbortController()
  const own = AbortSignal.any([asking.signal, signal])
  // The server reads a moment in whole seconds, with its offset.
  const from = new Date(Date.now() - LIFE_MS).toISOString().replace(/\.\d+Z$/, '+00:00')
  const since = new URLSearchParams({ since: from })
  const answers = await Promise.all(asks.map(async ([part, route]) => [part, await read(`${route}?${since}`, own).catch(() => null)]))
  if (own.aborted) return
  life = { ...life, ...Object.fromEntries(answers) }
  shape.live?.(life)
}

/**
 * Reads what is asked for only when its view is open. The roles are long and change seldom, so one answer stays until
 * the page is opened anew.
 */
function readOpened() {
  if (view === 'versions') readBeside('versions', 'versions.read')
  if (view === 'roles' && !parts.roles) readBeside('roles', 'page.roles')
}

/** The last ask beside the others. @type {AbortController | undefined} */
let asked

/**
 * Reads a part beside the others, since the daemon may look at GitHub first. No mark tells of a new one, so an open
 * view asks along with the others, and the daemon keeps its answer.
 * @param {keyof Parts} part
 * @param {string} route
 */
function readBeside(part, route) {
  asked?.abort()
  if (!running) return
  asked = new AbortController()
  take(part, route, AbortSignal.any([asked.signal, running.signal])).catch(() => {})
}

/** @param {AbortSignal} signal */
async function live(signal) {
  while (!signal.aborted) {
    try {
      const next = await follow(marks, signal)
      const held = marks
      if (held && (held.started !== next.started || held.unnamed !== next.unnamed)) {
        // What may be shown has changed: nothing read before stays, nor what is on its way.
        asked?.abort()
        asking?.abort()
        old = began
        parts = {}
        marks = undefined
        life = {}
        shape.live?.(life)
        draw()
      }
      const moved = PARTS.filter(
        ([part, , on]) => parts[part] == null || on.some((mark) => marks?.[mark] !== next[mark]),
      )
      readOpened()
      await Promise.all([
        ...moved.map(([part, route]) => take(part, route, signal)),
        takeLife(signal, (mark) => marks?.[mark] !== next[mark]),
      ])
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
if (deep && localStorage.getItem(CHOICE) === 'space') void choose('space')
visible()
