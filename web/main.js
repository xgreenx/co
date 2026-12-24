// The page: it holds the answers, reads again what changed, and shows what the address names.

import { called, clock, el, SETTLES, style } from './dom.js'
import { map } from './map/map.js'
import { learn } from './named.js'
import { opens, REST, stops, walk } from './needs.js'
import { forms } from './say/say.js'
import { AGAIN_MS, askWord, expectMerges, expectPress, follow, freeDisk, lately, press, pressList, read, reading, say, switchMerges, wishDocker } from './source.js'
import { arrive, leave, readTo } from './visit.js'
import { waiting } from './waiting.js'

/** @import { DockerWish, Life, Marks, Parts, Routes, Switching } from './answers.js' */

/** Each part, its route and the marks that move with it; the first is read first. */
const PARTS = /** @type {const} */ ([
  ['waits', 'page.waits', ['waits', 'store']],
  ['tasks', 'page.tasks', ['store', 'prs']],
  ['members', 'page.members', ['staff']],
  ['traffic', 'msg.traffic', ['mail']],
  ['switches', 'page.switches', ['store', 'quiet']],
])
/** The tasks are long and move with every write. The first change is read at once; what follows it waits, longer behind another window. */
const PACE_MS = 10_000
const BEHIND_MS = 60_000
/** So far back a shape that shows the members asks for what happened: nothing older is played. */
const DAY_MS = 60_000
/** How long the first picture waits for what the roles are called; later their names replace the keys. */
const NAMES_MS = 2_000
/** What a part is called where it got no answer; the others show that themselves. @type {Partial<Record<keyof Parts, string>>} */
const NAMES = {
  tasks: 'the tasks', members: 'the members', traffic: 'the messages', versions: 'the versions', missed: 'what changed',
  notes: 'the notes', roles: 'the roles', wishes: 'your wishes', merges: 'the merges', runs: 'the test runs', disk: 'the disk',
}
/** How long the list may take after a press without an answer. */
const LOOK_MS = 10_000
/** The longest a timer here waits: a browser fires one of 25 days at once. */
const LONGEST_MS = 24 * 60 * 60_000

/** @param {string} id */
const byId = (id) => /** @type {HTMLElement} */ (document.getElementById(id))
const dialog = /** @type {HTMLDialogElement} */ (byId('card'))
/** The button at the edge, with how many things wait. */
const needs = byId('needs')
let shape = map(byId('shape'), open, [needs])
/** Reads anew what waits. An old list shows no press, so without an answer none stays. */
const look = () =>
  take('waits', 'page.waits', AbortSignal.timeout(LOOK_MS)).then(() => {}, () => {
    old = began
    parts = { ...parts, waits: null }
    draw()
    awaitNext(null)
  })
/** When the next thing put off comes back, which moves no mark. @type {ReturnType<typeof setTimeout> | undefined} */
let returns
/** @param {Parts['waits']} waits */
function awaitNext(waits) {
  clearTimeout(returns)
  if (!waits) returns = setTimeout(() => running && look(), AGAIN_MS)
  const [next] = waits?.later ?? []
  // No sooner than a while from now, for a clock here that is ahead of the server's.
  if (next) returns = setTimeout(look, Math.min(Math.max(Date.parse(next.until) - Date.now(), AGAIN_MS), LONGEST_MS))
}
/** How many reads began, and the last of them that is too old to be drawn. */
let began = 0
let old = 0
/** The answer to a press. A read that began before it may not know of the press. @template T @param {Promise<T>} press */
const answered = (press) =>
  press.finally(() => {
    old = began
  })
/** The items with a press on its way, alone or in a list: none takes another. @type {Set<number>} */
const sending = new Set()
const says = forms(askWord, (sent) => answered(say(sent)))
byId('say').append(...says.company)
/** @typedef {{ acts: ReturnType<typeof import('./press.js').buttons>, says: ReturnType<typeof import('./say/ways.js').ways> }} Hand */
/** The buttons and the forms at what waits, once a card or a list has loaded them. @type {Hand | undefined} */
let hand

/** Loads them: every card and list shares one, which knows what was pressed and answered here. @returns {Promise<Hand>} */
async function tools() {
  const [{ buttons }, { ways }] = await Promise.all([import('./press.js'), import('./say/ways.js')])
  if (hand) return hand
  const acts = buttons(
    { press: (sent, passkey) => answered(press(sent, passkey)), expect: (sent) => expectPress({ send: 'press', ...sent }) },
    look,
    draw,
    sending,
  )
  acts.update(parts.waits?.items ?? [])
  return (hand = { acts, says: ways(says, draw) })
}

/** Has the disk measured anew; its mark tells when that is done. */
function measure() {
  if (asked?.part === 'disk') asked.stop.abort()
  readBeside('disk', 'disk.look', { again: 'true' })
}

/** Asks for the machine that Docker runs in, or lets it go. @param {DockerWish['wish']} wish */
async function wishMachine(wish) {
  try {
    return await wishDocker(wish)
  } finally {
    diskAsked = undefined
    readOpened()
  }
}

/** Turns merging by itself on or off. @param {Switching['switch']} to */
async function switchSelf(to) {
  try {
    return await switchMerges(to)
  } finally {
    readOpened()
  }
}

/** Deletes from the disk. A look that began before the press doesn't know of it. @param {string[]} marks */
async function free(marks) {
  if (asked?.part === 'disk') asked.stop.abort()
  try {
    const answer = await freeDisk(marks)
    if ('freeing' in answer && parts.disk) parts = { ...parts, disk: { ...parts.disk, ...answer } }
    draw()
    return answer
  } finally {
    // The run may be further than its answer, or have begun without one.
    diskAsked = undefined
    readOpened()
  }
}

/**
 * A view draws the answers, and the roles' view the one that the address names. One that holds a list can show an entry.
 * @typedef {{ update(parts: Parts, role?: string): void, show?(key: string): void }} View
 */

/** Each view's place and its link; the address names it, and the first where it names none. */
const VIEWS = /** @type {const} */ ([
  ['shape', 'to-tasks'],
  ['waits', 'to-waits'],
  ['missed', 'to-missed'],
  ['priorities', 'to-priorities'],
  ['merges', 'to-merges'],
  ['runs', 'to-runs'],
  ['ring', 'to-ring'],
  ['wishes', 'to-wishes'],
  ['versions', 'to-versions'],
  ['notes', 'to-notes'],
  ['roles', 'to-roles'],
  ['disk', 'to-disk'],
])
/** A script whose style comes beside it. @template T @param {Promise<T>} script @param {string} href */
const styled = async (script, href) => (await Promise.all([script, style(href)]))[0]

/**
 * The views whose scripts load when they are opened. One with a large style brings it along; the others' stand in the
 * page.
 * @type {Partial<Record<typeof VIEWS[number][0], (place: HTMLElement) => Promise<View>>>}
 */
const LATER = {
  waits: async (place) => {
    const [{ waits }, { together }, { acts, says }] = await Promise.all([import('./waits.js'), import('./together.js'), tools()])
    const several = el('div', 'several')
    const lists = together(
      several,
      { press: (sent, passkey) => answered(pressList(sent, passkey)), expect: expectPress },
      look,
      draw,
      sending,
      acts.stand,
    )
    const list = waits(place, acts, several, says)
    return {
      update(parts) {
        lists.update(parts.waits)
        list.update(parts, named())
      },
      show: list.show,
    }
  },
  priorities: async (place) => (await import('./priorities.js')).priorities(place, open, says.send),
  ring: async (place) => (await import('./ring/ring.js')).ring(place, open),
  versions: async (place) => (await import('./versions.js')).versions(place),
  missed: async (place) =>
    (await styled(import('./missed.js'), 'missed.css')).missed(place, open, () => since, () => void readMissed(), () => void playBack()),
  notes: async (place) => (await import('./notes.js')).notes(place),
  roles: async (place) => {
    const [{ roles }, { says }] = await Promise.all([import('./roles.js'), tools()])
    return roles(place, says)
  },
  wishes: async (place) => (await styled(import('./wishes.js'), 'wishes.css')).wishes(place),
  merges: async (place) => (await styled(import('./merges.js'), 'merges.css')).merges(place, switchSelf, expectMerges),
  runs: async (place) => (await styled(import('./runs.js'), 'runs.css')).runs(place, open),
  disk: async (place) => (await import('./disk.js')).disk(place, measure, free, wishMachine),
}
/** Those of them that were opened, `null` until their files are there. @type {Map<string, View | null>} */
const opened = new Map()

/** @param {typeof VIEWS[number][0]} name */
async function load(name) {
  const later = LATER[name]
  if (!later || opened.has(name)) return
  opened.set(name, null)
  const place = byId(name)
  const one = await later(place).catch(() => null)
  opened.set(name, one)
  one?.update(parts, role)
  if (name === 'waits') showNamed()
  if (!one) {
    const again = el('button', 'button', 'Load the page again')
    again.addEventListener('click', () => location.reload())
    place.replaceChildren(el('p', 'none', 'This view did not load.'), again)
  }
}

/** @type {typeof VIEWS[number][0]} */
let view = 'shape'

/** @type {Parts} */
let parts = {}
/** @type {Marks | undefined} */
let marks
/** Those up to which every part was read. A read that the hidden page broke off is made again from them. @type {Marks | undefined} */
let settled
/** Since when the owner was away, as `arrive` tells it. @type {string | undefined} */
let since
/** What happened to the tasks lately, for a shape that shows the members. @type {Life['day']} */
let day
/** @type {string | undefined} */
let role

/** The parts whose last read got no answer. @type {Set<keyof Parts>} */
const lost = new Set()
/** Whether the marks themselves got none. */
let offline = false

/** Says what the page shows from before, since no answer came. A view that has nothing to show says so itself. */
function tell() {
  const beside = (/** @type {keyof Parts} */ part) => part !== view && VIEWS.some(([name]) => name === part)
  const names = [...lost].filter((part) => parts[part] && !beside(part)).flatMap((part) => NAMES[part] ?? [])
  byId('lost').textContent = offline
    ? 'No connection. Trying again.'
    : names.length ? `No answer for ${new Intl.ListFormat('en').format(names)}. Shown as before; asking again.` : ''
}

function draw() {
  tell()
  const { waits } = parts
  const all = waiting(waits).length + (waits?.hidden ?? 0)
  const unread = parts.tasks?.unread ?? 0
  byId('unread').textContent = unread ? `${unread} ${unread === 1 ? 'task' : 'tasks'} not read whole` : ''
  byId('count').replaceChildren(
    ...(all
      ? [el('b', '', `${all}`), el('span', '', all === 1 ? 'thing waits on you' : 'things wait on you')]
      : waits === null
        ? ['What waits on you has no answer now']
        : []),
    ...(waits?.hidden ? [el('small', 'quiet', `${waits.hidden} of them kept off this page; ask in the chat`)] : []),
  )
  byId('count').hidden = !!waits && !all
  needs.hidden = !all
  needs.textContent = `${all}`
  needs.ariaLabel = `${all} ${all === 1 ? 'thing waits' : 'things wait'} for you: open`
  const stopped = !!parts.switches?.stopped
  document.body.classList.toggle('stopped', stopped)
  byId('more').ariaLabel = stopped ? 'More: all work stands still' : 'More'
  shape.update(parts)
  says.update(parts)
  hand?.acts.update(waits?.items ?? [])
  for (const one of opened.values()) one?.update(parts, role)
  drawRole()
  drawView()
  void drawCard()
}

/** The playback that runs on the map. @type {AbortController | undefined} */
let playing

/** Draws the role that the address names; a card over it leaves it. */
function drawRole() {
  const name = location.hash.match(/^#roles\/(.+)$/)?.[1]
  if (!location.hash.startsWith('#task/')) role = name
  opened.get('roles')?.update(parts, role)
}

/** The button between the flat map and the space. */
const depth = byId('depth')
/** Where the choice between them is kept. */
const CHOICE = 'shape'
/** The canvas whose 3D the browser took away. @type {HTMLCanvasElement | undefined} */
let taken
/** The parts of the head, which lie over the space. */
const head = /** @type {HTMLElement[]} */ ([...(document.querySelector('header')?.children ?? [])])
/** Whether this browser draws in 3D. */
const deep = !!document.createElement('canvas').getContext('webgl2')

/** @param {'map' | 'space'} name */
async function choose(name) {
  taken = undefined
  const next = name === 'space' ? await import('./space/space.js').catch(() => null) : null
  shape.close()
  try {
    if (name === 'space' && !next) throw new Error('the space did not load')
    shape = next ? next.space(byId('shape'), open, { bar: byId('rest'), over: head, beside: [needs], put, move }, stand) : map(byId('shape'), open, [needs])
  } catch {
    return flat()
  }
  depth.textContent = next ? 'Flat map' : 'In 3D'
  shape.update(parts)
  // The new shape has not heard of the card that stands.
  stood = ''
  side?.again()
  void drawCard()
  if (running) void takeDay(running.signal).catch(() => {})
}

/** Puts a member on a task, as the form of the task's card does. @type {import('./space/carry.js').Put} */
const put = (member, task) => says.reach((form) => form.put(task, member))
/** Moves a task to an orbit, as the button on its card does. @type {import('./space/shift.js').Move} */
const move = (task, to) => says.reach((form) => form.open({ title: called(task), make: () => ({ says: 'orbit', task: task.id, to }) }))

/** Where 3D fails, the flat map stands in. */
function flat() {
  shape.close()
  shape = map(byId('shape'), open, [needs])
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
function showNamed() {
  const key = named()
  if (key) opened.get('waits')?.show?.(key)
}

/** The views in the menu until the owner chooses. @type {string[]} */
const FIRST = VIEWS.slice(0, 8).map(([name]) => name)
/** Those he chose, in his order. A view that a later version brings is none of them, so it stands under "More". */
let chosen = FIRST
try {
  // Only this browser keeps them.
  const kept = JSON.parse(localStorage.getItem('menu') ?? '[]').filter((/** @type {string} */ name) => VIEWS.some(([one]) => one === name))
  if (kept.length) chosen = kept
} catch {
  // What is no choice is none.
}
/** Puts the tabs in his order. */
function arrange() {
  const tabs = byId('to-tasks').parentElement
  for (const name of chosen) for (const [one, link] of VIEWS) if (one === name) tabs?.append(byId(link))
  for (const [name, link] of VIEWS) if (!chosen.includes(name)) tabs?.append(byId(link))
  tuck()
}
/** The open view has its tab, chosen or not. */
function tuck() {
  for (const [name, link] of VIEWS) byId(link).hidden = name !== view && !chosen.includes(name)
}
const panel = byId('under')
/** @type {Promise<ReturnType<typeof import('./menu.js').menu>> | undefined} */
let menu
panel.addEventListener('beforetoggle', (event) => {
  if (/** @type {ToggleEvent} */ (event).newState !== 'open') return
  panel.style.setProperty('--at', `${byId('more').offsetLeft}px`)
  menu ??= styled(import('./menu.js'), 'menu.css').then(({ menu }) =>
    menu(byId('views'), VIEWS.map(([name, link]) => ({ name, tab: byId(link) })), FIRST, chosen, (names) => {
      chosen = names
      arrange()
    }))
  menu.then((it) => it.opens(), () => (menu = undefined))
})
/** In a narrow window the buttons in the head's row stand under "More" too. */
const narrow = matchMedia('(max-width: 37.5rem)')
const fold = () => (narrow.matches ? panel.append(byId('rest')) : panel.after(byId('rest')))
narrow.addEventListener('change', fold)
fold()
arrange()

/** Shows the view that the address names; a card opens over the view that stands. */
function drawView() {
  const name = location.hash.slice(1).split('/')[0]
  if (name !== 'task') view = VIEWS.find(([place]) => place === name)?.[0] ?? 'shape'
  tuck()
  for (const [place, link] of VIEWS) {
    byId(place).hidden = place !== view
    const tab = byId(link)
    const opens = place === view && !tab.ariaCurrent
    tab.ariaCurrent = place === view ? 'page' : null
    // In a narrow window the row of tabs is wider than the window.
    if (opens) tab.parentElement?.scrollTo({ left: tab.offsetLeft - tab.parentElement.offsetLeft - tab.parentElement.clientWidth / 3 })
  }
  void load(view)
  depth.hidden = view !== 'shape' || !deep
  if (view !== 'shape') playing?.abort()
  if (view === 'missed' && parts.missed) readTo(parts.missed.next ?? parts.missed.until)
}

/** The card's script, loaded when a card is first opened. @type {typeof import('./card.js') | undefined} */
let made
/** Loads it with the buttons and the forms on a card. */
const cards = async () => (await Promise.all([import('./card.js'), tools()]))[0]
/** Where the card stands in its window. */
const stage = el('div', 'stage')
/** The cards of the tasks that wait, one after another, while the address was reached by their button. */
const round = walk((task) => turn(task))
dialog.append(stage, round.place)
/** Where the card stands: beside the space, or over the view. @type {ReturnType<typeof import('./card.js').beside> | undefined} */
let side
/** Shows the card's place, beside the space where the card's script is there. */
function showCard() {
  if (side) side.show(view === 'shape' && !!shape.cover)
  else if (!dialog.open) dialog.showModal()
}
/** The address of the card that stands, once the page it names was opened. */
let stood = ''
const inRound = () => !!history.state?.round
const waits = () => stops(parts, opens(hand?.acts, hand?.says))
/** When the card where nothing waits any more makes room for the next. @type {ReturnType<typeof setTimeout> | undefined} */
let passes
/** How many cards came up so far. */
let turns = 0

needs.addEventListener('click', () => {
  const [first] = waits()
  if (first === undefined) return nothing()
  history.pushState({ card: true, round: true }, '', `#task/${first}`)
  stage.inert = true
  void drawCard().then(() => {
    // The window gives it to its first open button, the arrow back.
    if (document.activeElement instanceof HTMLElement) document.activeElement.blur()
    settle(++turns)
  })
})

/** A press meant for what stood there before is not taken by the card that came up as the mineth. @param {number} mine */
function settle(mine) {
  setTimeout(() => {
    if (mine !== turns) return
    stage.inert = false
    // The button that had the focus went with its card.
    if (dialog.open && !dialog.contains(document.activeElement?.closest('button, a, summary, input, textarea') ?? null)) stage.querySelector('h2')?.focus({ preventScroll: true })
  }, SETTLES)
}

/** Says over the view that nothing waits, for a moment or until a touch. */
function nothing() {
  const place = byId('nothing')
  place.textContent = 'Nothing waits for you.'
  const over = new AbortController()
  const end = () => {
    place.textContent = ''
    over.abort()
  }
  const timer = setTimeout(end, 2_000)
  over.signal.addEventListener('abort', () => clearTimeout(timer))
  addEventListener('pointerdown', end, { signal: over.signal })
}

/** The card folds away and that of `stop` comes up; without one, the walk is over. @param {string} [stop] */
async function turn(stop) {
  stay()
  const mine = ++turns
  const calm = matchMedia('(prefers-reduced-motion: reduce)').matches
  stage.inert = true
  const folds = calm ? undefined : stage.animate([{}, { opacity: 0, transform: 'translateY(-12%) scale(0.86)' }], { duration: 220, easing: 'ease-in', fill: 'forwards' })
  // A window that closes meanwhile cancels it.
  await folds?.finished.catch(() => {})
  if (mine !== turns) return folds?.cancel()
  if (inRound()) {
    if (stop === undefined) {
      close()
      nothing()
    } else {
      history.replaceState(history.state, '', `#task/${stop}`)
      await drawCard()
      if (!calm) stage.animate([{ opacity: 0, transform: 'translateY(14%) scale(0.94)' }, {}], { duration: 260, easing: 'ease-out' })
    }
  }
  folds?.cancel()
  settle(mine)
}

/** The card that stands stays. */
function stay() {
  clearTimeout(passes)
  passes = undefined
}

/** Shows how far he is; once nothing waits at this stop any more, the next one comes, unless he reads a page of the card. @param {string} here */
function pass(here) {
  if (!inRound()) return round.hide()
  // Without an answer nobody knows what still waits.
  if (!parts.waits) return stay()
  const all = waits()
  round.show(all, here)
  if (all.includes(here) || shown?.reads()) stay()
  else passes ??= setTimeout(() => void turn(round.after()), made?.STAYS)
}
/** The one that stands open. @type {ReturnType<typeof import('./card.js').card> | undefined} */
let shown
/** The card of what waits without a task, while it stands. @type {ReturnType<typeof import('./card.js').rest> | undefined} */
let rests

/** Shows the card of the task that the address names. */
async function drawCard() {
  const named = () => {
    const id = location.hash.match(/^#task\/([^/]+)/)?.[1]
    return parts.tasks?.tasks.find((one) => one.id === id)
  }
  // While the tasks are read the card's files load, and no card stands with what may no longer be shown.
  if (parts.tasks === undefined && /^#task\/T-/.test(location.hash)) {
    void cards().catch(() => null)
    if (shown || rests || !dialog.open) {
      shown?.clear()
      rests?.clear()
      shown = rests = undefined
      stood = ''
      stay()
      stage.replaceChildren(el('p', 'none quiet', 'Reading the task…'))
      showCard()
    }
    return
  }
  /** Whether the address is that of the last stop. */
  const last = () => inRound() && location.hash === `#task/${REST}`
  if ((named() || last()) && !made) {
    const loaded = await cards().catch(() => null)
    if (!loaded && (named() || last())) {
      const again = el('button', 'button', 'Load the page again')
      again.addEventListener('click', () => location.reload())
      stage.replaceChildren(el('div', 'failed', el('p', '', 'The card did not load.'), again))
      showCard()
    }
    if (!loaded || made) return
    made = loaded
    if (dialog.open) dialog.close()
    const under = /** @type {HTMLElement} */ (byId('to-tasks').parentElement)
    side = made.beside(dialog, under, (covers, held) => shape.cover?.(covers, held), close)
    side.turns(() => void drawCard())
  }
  const task = named()
  if (!task) {
    shown?.clear()
    shown = undefined
  }
  if (task || !last()) {
    rests?.clear()
    rests = undefined
  }
  if (made && hand && task) {
    shown ??= made.card(stage, hand.acts, hand.says, close)
    shown.show(task, parts)
    pass(task.id)
  } else if (made && hand && last()) {
    rests ??= made.rest(stage, hand.acts, hand.says, close)
    rests.show(parts)
    pass(REST)
  } else {
    stay()
    round.hide()
    stood = ''
    if (side) side.hide()
    else dialog.close()
    shape.card?.()
    return
  }
  showCard()
  if (stood === location.hash) return
  stood = location.hash
  if (task) shape.card?.(task.id)
  if (stood.endsWith('/needs')) shown?.needs()
}

/** Opens a card, at its question where that is asked for. @param {string} task @param {'needs'} [page] */
function open(task, page) {
  const address = `#task/${task}${page ? `/${page}` : ''}`
  // One card takes the place of another, so that one step back leaves both.
  if (history.state?.card) history.replaceState({ card: true }, '', address)
  else history.pushState({ card: true }, '', address)
  stood = ''
  void drawCard()
}

/** Closes the card as "back" does, or in place when the page was opened at it. */
function close() {
  if (history.state?.card) return history.back()
  history.replaceState(null, '', location.pathname)
  void drawCard()
}

// Beside the space the key is the card's too while the space has the focus.
addEventListener(
  'keydown',
  (event) => {
    if (event.key !== 'Escape' || !side?.on() || document.querySelector('dialog:modal')) return
    event.preventDefault()
    event.stopPropagation()
    if (!shown?.back()) close()
    else void drawCard()
  },
  { capture: true },
)
// A page of the card closes first. The key is taken before it cancels the dialog: a browser lets a page stop only the
// first `cancel` after a press.
dialog.addEventListener('keydown', (event) => {
  if (event.key === 'Escape' && shown?.back()) {
    event.preventDefault()
    if (shown) void drawCard()
  }
})
dialog.addEventListener('cancel', (event) => {
  event.preventDefault()
  // The gesture "back" of a phone comes without a key.
  if (!event.cancelable || !shown?.back()) close()
})
dialog.addEventListener('click', (event) => {
  if (event.target === dialog && !side?.on()) close()
  // He may have closed the page that kept the next card waiting.
  else if (inRound() && shown) void drawCard()
})
addEventListener('popstate', () => {
  const before = view
  drawView()
  drawRole()
  readOpened(view !== before)
  void drawCard()
  showNamed()
})

/** Settles once the page knows what the roles are called: no other part is drawn before. */
let naming = Promise.resolve()

/**
 * Reads a part and draws it. What waits is read again when a newer read was drawn or a press was answered meanwhile.
 * @param {keyof Parts} part
 * @param {keyof Routes} route
 * @param {AbortSignal} signal
 * @param {Record<string, string>} [fields] of its ask
 * @returns {Promise<boolean>} whether an answer came
 */
async function take(part, route, signal, fields) {
  const mine = ++began
  const answer = await (part === 'traffic' ? lately(signal) : read(route, signal, fields)).catch(() => null)
  if (part !== 'look') await naming
  signal.throwIfAborted()
  if (part === 'waits') {
    if (mine <= old) return take(part, route, signal, fields)
    old = mine
    awaitNext(/** @type {Parts['waits']} */ (answer))
  }
  // What is read beside the others is asked for without a change. An equal answer leaves it as it stands, with what is
  // marked in it and a press that has begun.
  if (answer) lost.delete(part)
  else lost.add(part)
  // What was read before stays without an answer, but for the list of what waits: an old one shows no press.
  const now = answer ?? (part === 'waits' ? null : (parts[part] ?? null))
  const same = !PARTS.some(([one]) => one === part) && JSON.stringify(now) === JSON.stringify(parts[part])
  if (!same) parts = { ...parts, [part]: now }
  if (part === 'look') learn(parts.look?.names ?? {})
  draw()
  if (part === 'traffic') play()
  return !!answer
}

/** Has the members do what happened, where the shape shows them. */
const play = () => shape.live?.({ day, moves: parts.traffic })

/** The last ask for the day. @type {AbortController | undefined} */
let asking

/**
 * Reads the day where the shape shows the members. A new ask ends the one before.
 * @param {AbortSignal} signal
 */
async function takeDay(signal) {
  if (!shape.live) return
  asking?.abort()
  asking = new AbortController()
  const own = AbortSignal.any([asking.signal, signal])
  // The server reads a moment in whole seconds, with its offset.
  const since = new Date(Date.now() - DAY_MS).toISOString().replace(/\.\d+Z$/, '+00:00')
  const answer = await read('page.day', own, { since }).catch(() => null)
  if (own.aborted) return
  day = answer ?? day ?? null
  play()
  if (!answer) throw new Error('the day has no answer')
}

/**
 * Reads what is asked for only when its view is open. The roles are long, so they are read when their view opens and
 * when the staff has changed since.
 * @param {boolean} [opens]
 */
function readOpened(opens = false) {
  tell()
  if (view === 'versions') readBeside('versions', 'versions.read')
  if (view === 'notes') readBeside('notes', 'page.notes')
  if (view === 'merges') {
    readBeside('merges', 'page.merges')
    takeTitles()
  }
  if (view === 'runs') readBeside('runs', 'page.runs')
  if (view === 'wishes') readBeside('wishes', 'page.wishes')
  if (view === 'disk' && (opens || !parts.disk || told?.disk !== diskAsked)) readBeside('disk', 'disk.look')
  if (view === 'roles' && (opens || !parts.roles || told?.staff !== staffAsked)) readBeside('roles', 'page.roles')
  if (view === 'missed' && !parts.missed) void readMissed()
}

/** The newest marks, whose parts may still be on their way. @type {Marks | undefined} */
let told
/** The staff's mark when the roles were last asked. @type {Marks['staff'] | undefined} */
let staffAsked
/** The disk's mark when the disk was last asked. @type {Marks['disk'] | undefined} */
let diskAsked
/** When a part beside the others is asked for again that got no answer. @type {ReturnType<typeof setTimeout> | undefined} */
let later
function besideAgain() {
  clearTimeout(later)
  later = setTimeout(() => running && readOpened(), AGAIN_MS)
}
/** The ask under way beside the others. @type {{ part: keyof Parts, stop: AbortController, signal: AbortSignal } | undefined} */
let asked

/**
 * Reads a part beside the others, since the daemon may look at GitHub first. No mark tells of a new one, so an open
 * view asks along with the others, and the daemon keeps its answer. An ask for the same part that is under way stays.
 * @param {keyof Parts} part
 * @param {keyof Routes} route
 * @param {Record<string, string>} [fields] of its ask
 */
function readBeside(part, route, fields) {
  if (!running || (asked?.part === part && !asked.signal.aborted)) return
  asked?.stop.abort()
  const stop = new AbortController()
  const mine = { part, stop, signal: AbortSignal.any([stop.signal, running.signal]) }
  const then = told
  asked = mine
  if (part === 'roles') staffAsked = told?.staff
  if (part === 'disk') diskAsked = told?.disk
  take(part, route, mine.signal, fields)
    .catch(() => true)
    .then((came) => {
      if (asked !== mine) return
      asked = undefined
      if (!came) {
        if (part === 'roles') staffAsked = undefined
        if (part === 'disk') diskAsked = undefined
        return besideAgain()
      }
      // What a mark told of while the answer was on its way may not be in it.
      if (told !== then) readOpened()
    })
}

/** The last ask for the titles of the requests that merge. @type {AbortController | undefined} */
let titling

/** Reads those titles in an ask of their own, so that the list never waits for GitHub. A new ask ends the one before. */
function takeTitles() {
  if (!running) return
  titling?.abort()
  titling = new AbortController()
  take('titles', 'page.merge_titles', AbortSignal.any([titling.signal, running.signal])).catch(() => {})
}

/** When the tasks were last read for a change, and whether they changed since. */
let paced = -Infinity
let late = false
/** Ends the wait of late tasks early. @type {AbortController | undefined} */
let rest

const left = () => Math.max(0, paced + (document.hasFocus() ? PACE_MS : BEHIND_MS) - performance.now())
addEventListener('focus', () => rest?.abort())

/** The next marks; those held once more when late tasks may be read. @param {AbortSignal} signal */
async function moves(signal) {
  // After a lost connection nothing may have moved: asked without marks, the server answers at once.
  if (offline) return follow(undefined, signal)
  if (!late || !marks) return follow(marks, signal)
  const over = new AbortController()
  rest = over
  const timer = setTimeout(() => over.abort(), left())
  try {
    return await follow(marks, AbortSignal.any([signal, over.signal]))
  } catch (error) {
    if (signal.aborted || !over.signal.aborted) throw error
    return marks
  } finally {
    clearTimeout(timer)
  }
}

/** The reading of what the owner missed that is on its way. @type {AbortController | undefined} */
let missing

/** Reads what happened since the last visit, up to now. */
async function readMissed() {
  if (missing || !running || !since) return
  const mine = (missing = new AbortController())
  const signal = AbortSignal.any([mine.signal, running.signal])
  try {
    const { happened } = await import('./missed.js')
    const answer = await happened(since, signal).catch(() => null)
    signal.throwIfAborted()
    parts = { ...parts, missed: answer }
    draw()
    if (!answer) besideAgain()
  } catch {
    // The next move asks again.
  } finally {
    if (missing === mine) missing = undefined
  }
}

/** Plays back on the map what the owner missed. */
async function playBack() {
  const { missed, tasks } = parts
  if (!missed) return
  location.hash = '#shape'
  playing?.abort()
  const { signal } = (playing = new AbortController())
  const { playback } = await styled(import('./playback.js'), 'playback.css')
  // On a phone the flat map tells it.
  if (deep && !shape.live && matchMedia('(pointer: fine)').matches) await choose('space')
  const names = new Map(tasks?.tasks.map((task) => [task.id, called(task)]))
  const name = (/** @type {string} */ task) => missed.titles[task] ?? names.get(task) ?? task
  await playback(byId('shape'), () => shape, missed, name, cardOf, cardClosed, signal)
}

/** Opens a task's card; an ended task has none. @param {string} task */
function cardOf(task) {
  if (parts.tasks?.tasks.some(({ id }) => id === task)) open(task)
}

/** Ends once no card is open, however it was opened. */
async function cardClosed() {
  // One that was just named opens once its script is there.
  await drawCard()
  if (dialog.open) await new Promise((done) => dialog.addEventListener('close', done, { once: true }))
}

/** Throws where no answer came. @param {Promise<boolean>} came */
async function sure(came) {
  if (!(await came)) throw new Error('no answer')
}

/** @param {AbortSignal} signal */
async function live(signal) {
  /** The reads of this time in view, each by itself: none waits for another. @type {Map<string, ReturnType<typeof reading>>} */
  const reads = new Map()
  /**
   * Reads `name` where it is not on its way yet, or once more after that when it `moved`.
   * @param {string} name
   * @param {boolean} moved
   * @param {(signal: AbortSignal) => Promise<unknown>} ask throws without an answer
   */
  const keep = (name, moved, ask) => {
    const one = reads.get(name) ?? reading(ask, () => queueMicrotask(whole))
    reads.set(name, one)
    if (moved || !one.busy()) one.again()
  }
  /** Says when all was read. */
  const whole = () => {
    if (signal.aborted || [...reads.values()].some((one) => one.busy())) return
    settled = marks
    byId('read').textContent = `Read at ${clock(new Date())}`
  }
  const stop = () => reads.forEach((one) => one.stop())
  signal.addEventListener('abort', () => {
    stop()
    marks = settled
  })
  while (!signal.aborted) {
    try {
      const next = await moves(signal)
      const held = marks
      told = next
      offline = false
      tell()
      if (held && (held.started !== next.started || held.unnamed !== next.unnamed)) {
        // What may be shown has changed: nothing read before stays, nor what is on its way.
        stop()
        reads.clear()
        lost.clear()
        asked?.stop.abort()
        titling?.abort()
        missing?.abort()
        missing = undefined
        asking?.abort()
        old = began
        parts = {}
        marks = settled = undefined
        day = undefined
        play()
        draw()
      }
      const has = marks
      const stirs = (/** @type {typeof PARTS[number]} */ [, , on]) => on.some((/** @type {keyof Marks} */ mark) => has?.[mark] !== next[mark])
      const moved = PARTS.filter((one) => parts[one[0]] == null || stirs(one))
      const changed = !!parts.tasks && (late || moved.some(([part]) => part === 'tasks'))
      late = changed && left() > 0
      if (changed && !late) paced = performance.now()
      const now = PARTS.filter((one) => (changed && one[0] === 'tasks' ? !late : moved.includes(one)))
      if (!parts.look) {
        const first = Promise.withResolvers()
        if (!reads.has('look')) naming = Promise.race([first.promise, new Promise((done) => setTimeout(done, NAMES_MS))]).then(() => {})
        keep('look', false, (own) => sure(take('look', 'page.look', own)).finally(() => first.resolve(undefined)))
      }
      readOpened()
      if (marks?.store !== next.store || marks?.mail !== next.mail) shown?.again()
      if (marks?.deploys !== next.deploys) shown?.deployed()
      // A list of what waits that did not come is asked for again by `awaitNext`.
      for (const one of now) keep(one[0], stirs(one), (own) => (one[0] === 'waits' ? take(one[0], one[1], own) : sure(take(one[0], one[1], own))))
      if (shape.live && (!day || has?.store !== next.store)) keep('day', has?.store !== next.store, takeDay)
      marks = next
      whole()
    } catch {
      if (signal.aborted) return
      offline = true
      tell()
      await new Promise((again) => setTimeout(again, AGAIN_MS))
    }
  }
}

/** @type {AbortController | undefined} */
let running
function visible() {
  running?.abort()
  running = undefined
  missing = undefined
  if (document.hidden) return leave()
  const from = arrive()
  if (from !== since) {
    since = from
    parts = { ...parts, missed: undefined }
  }
  running = new AbortController()
  void live(running.signal)
}
document.addEventListener('visibilitychange', visible)
draw()
if (deep && localStorage.getItem(CHOICE) === 'space') void choose('space')
visible()
