// The tasks as planets in a wide space round what waits on the owner: far away small lights, close by each with its
// inside moving. A picture is drawn only while something moves.

import { called, el, style } from '../dom.js'
import { turnTo, within } from '../map/camera.js'
import { places } from '../map/places.js'
import { awake, spoken } from '../map/planet.js'
import { ORBITS } from '../orbits.js'
import { Scene, Vector3, WebGLRenderer } from '../three/three.js'
import { waiting } from '../waiting.js'
import { arrows } from './arrows.js'
import { carry } from './carry.js'
import { crowd, RING } from './crowd.js'
import { ground } from './ground.js'
import { hands } from './hands.js'
import { big, inside as insides, REACH } from './inside.js'
import { line } from './line.js'
import { FULL, GONE } from './look.js'
import { chipless, rested } from './look/chip.js'
import { plain } from './look/plain.js'
import { beat, mark, marked, past, spots } from './marks.js'
import { names } from './names.js'
import { pull } from './pull.js'
import { said } from './said.js'
import { shift } from './shift.js'
import { signs } from './signs.js'
import { titles } from './titles.js'
import { touch } from './touch.js'
import { view } from './view.js'

// The style comes with the script.
await style('space.css')

/** @import { Object3D } from 'three' */
/** @import { Parts, Shape, Task, Tasks } from '../answers.js' */
/** @import { Places } from '../map/places.js' */
/** @import { Put } from './carry.js' */
/** @import { Move } from './shift.js' */
/** @import { Thing } from './hands.js' */
/** @import { Look, Planet } from './look.js' */
/** @import { Named } from './names.js' */
/** @import { Title } from './titles.js' */

/**
 * @typedef {Thing & {
 *   id: string, task: Task, asks: number, share: number, awake: boolean, title: HTMLButtonElement, mark: HTMLElement, deep: number,
 *   angle: number, distance: number, orbit: number, goal: { angle: number, distance: number },
 *   planet: Planet, touch: ReturnType<typeof touch>,
 *   painted: boolean, bare: boolean, star: boolean,
 * }} Body angle: without what the orbit has turned; orbit: its number from the sun; painted: or being painted; bare: not painted yet; star: of a big
 *   task
 */

const SUN = 90
/** Seconds for a whole round on the innermost orbit; an outer one takes longer, as round a real sun. */
const LAP = 75
/** From this radius on the screen a press opens the task; a smaller one is flown to. */
const NEAR = 120
/** From this one he travels with it. */
const COMPANY = 12
const STEP_OUT = 34
/** What a planet from far takes up at least, px of radius. */
const LIGHT = 5
/** A pointer this close to its middle means a planet, however small it is, px. */
const LEAST = 20
/** Dots a point, each way: at most, and where a processor draws. */
const SHARPEST = 1.35
const COARSE = 0.5
/** Pictures a second: at rest from `rest` to `close`, and `close` with a planet close by; `touched` to `most` just after a touch or while a member flies; `away` once he has been away for a while. */
const PICTURES = { rest: 12, close: 20, touched: 30, away: 5, most: 60 }
const TOUCHED_MS = 10_000
const AWAY_MS = 180_000
const GONE_MS = 1_200_000
/** Behind another window it goes on this long. */
const BEHIND_MS = 5000
const SLOW_PICTURE_MS = 20
/** A flight into a task or out of it takes this long, a little longer than the parts and the rest of the space take. */
const IN_MS = 900
/** The words of a star clear this many of its radii, for its parts, and he leaves a task once he is this many times as far away as its whole takes. */
const ROUND_STAR = 2.7
const LEAVES = 1.7
/** Between the words of two parts, in pixels: the dark ground of one would dim the letters of the next. */
const AIR = 6

/**
 * It throws where the browser has no 3D.
 * @param {HTMLElement} place
 * @param {(task: string, page?: 'needs') => void} open
 * @param {{ bar: HTMLElement, over: HTMLElement[], beside?: HTMLElement[], put?: Put, move?: Move }} head the bar its button stands in, what lies over
 *   it at its top and its foot, and what stands in it anywhere: words and arrows keep clear of both; put puts a member on a task, move a task on an orbit
 * @param {(canvas: HTMLCanvasElement) => void} lost the browser took its 3D away; the canvas hears when it is back
 * @param {Look} [look]
 * @returns {Shape}
 */
export function space(place, open, { bar, over, beside = [], put, move }, lost, look = plain) {
  const renderer = new WebGLRenderer({ powerPreference: 'low-power' })
  const off = new AbortController()
  const { signal } = off
  const still = matchMedia('(prefers-reduced-motion: reduce)')
  const V = view()
  const scene = new Scene()
  const heaven = look.sky({ radius: SUN })
  const small = look.far()
  const floor = ground()
  const crew = crowd(look.flock(), look.pods(), (task) => (task === null ? sun : bodies.get(task)))
  scene.add(heaven.behind, heaven.sun, floor.group, small.object, crew.object)
  renderer.setClearColor('#05070c')

  const count = el('b', '')
  const words = el('span', '')
  const sunTitle = el('a', 'space-title space-sun', count, words)
  sunTitle.href = '#waits'
  sunTitle.draggable = false
  const layer = el('div', 'space-titles', sunTitle)
  /** The task that a playback tells of: its planet alone shines. An ended one is told at the sun. @type {string | undefined} */
  let told
  /** @param {Body} one */
  const shines = (one) => (told === undefined || one.id === told)
  const outside = arrows()
  const home = el('button', 'button space-home', 'Whole space')
  home.type = 'button'
  home.addEventListener('click', () => whole())
  const none = el('p', 'none quiet')
  const sky = el('div', 'space-sky', renderer.domElement, layer)
  sky.tabIndex = -1
  place.classList.add('space')
  place.append(sky, outside.layer, none)
  const chooser = look.chooser?.(bar, () => {
    decided.show(chooser?.decisions() ?? true)
    moved()
  })
  bar.prepend(home)
  const setTitles = titles()
  const named = names(layer)
  const signed = signs(layer)

  /** @type {Thing} */
  const sun = { title: sunTitle, at: new Vector3(), seenAt: new Vector3(), radius: SUN, reach: 1.8, px: 0, x: 0, y: 0, seen: false }
  /** @type {Map<string, Body>} */
  const bodies = new Map()
  /** The bodies as the tasks come. @type {Body[]} */
  let order = []
  /** @type {Places | undefined} */
  let spread
  let outer = 0
  let asksAll = 0

  let frame = 0
  let timer = 0
  let last = 0
  let clock = 0
  /** By orbit: the seconds of a round, and how far it has turned. */
  let laps = [LAP, LAP, LAP, LAP]
  const turned = [0, 0, 0, 0]
  let calm = 1
  let touched = performance.now()
  let front = true
  let behind = 0
  let ready = false
  let begun = false
  /** The task whose card is open. @type {string | undefined} */
  let carded
  let sharp = chipless(renderer) ? COARSE : SHARPEST
  let blunt = false
  /** @type {number[]} */
  let took = []

  const task = insides({
    look,
    layer,
    scene,
    fly: (one) => press(one),
    moved: () => moved(),
    fresh: () => void prepare(),
  })
  /** What he can press and see here: the tasks, or the star of the one he is in with its parts. */
  const here = () => {
    const star = task.in()
    return star ? [star, ...task.bodies()] : order
  }

  /** @param {Thing} thing */
  const close = ({ radius }) =>
    V.from(radius, radius === SUN ? V.size.h * 0.2 : Math.min(V.size.h * 0.29, V.wide() * 0.29, 420))
  /** @param {Thing} thing @param {number} [far] */
  function fly(thing, far = close(thing)) {
    if (task.in() && !here().some((one) => one === thing)) {
      task.leave()
      return afterLeaving(() => V.fly(thing.at, { far, still: still.matches, ms: IN_MS }))
    }
    V.fly(thing.at, { far, still: still.matches })
    moved()
  }
  /** Aims at where things stand once he is out of the task. @param {() => void} aim */
  function afterLeaving(aim) {
    travel(0, 1)
    aim()
    travel(0)
    moved()
  }
  /** @param {Body} one */
  function enter(one) {
    task.enter(one)
    V.fly(one.at, { ...V.whole(REACH, edges()), usual: true, still: still.matches, ms: IN_MS })
    moved()
  }
  /** @param {Thing} thing */
  function press(thing) {
    if (thing === sun && thing.px > NEAR) location.hash = '#waits'
    else if (!('task' in thing)) fly(thing)
    else {
      const one = /** @type {Body} */ (thing)
      // A playback goes on from the whole space, and waits only while a card is open.
      if (one.star && task.in() !== one && told === undefined) enter(one)
      else if (task.in() && !one.star && one.px < NEAR) fly(one)
      else open(one.task.id)
    }
  }
  const covers = (all = over) => all.filter((one) => one.offsetWidth).map(box)
  /** How far what stays over the space reaches down from its top, and up from its foot; an open menu soon goes. */
  function edges(boxes = covers(over.filter((one) => !one.closest(':popover-open')))) {
    const high = boxes.filter(({ y, bottom }) => y + bottom < V.size.h)
    const low = boxes.filter((one) => !high.includes(one))
    return { top: Math.max(0, ...high.map(({ bottom }) => bottom)), foot: Math.max(0, ...low.map(({ y }) => V.size.h - y)) }
  }
  function whole(quick = false) {
    const ms = task.in() ? IN_MS : undefined
    task.leave()
    V.fly(null, { ...V.whole(outer, edges()), usual: true, still: quick || still.matches, ms })
    moved()
  }
  /** Whether a thing stands in the last picture with room for its words. @param {Thing} thing */
  function stands({ x, y, seen }) {
    const { top, foot } = edges()
    const { left, right } = V.room
    return seen && x > left + STEP_OUT && y > top + STEP_OUT && x < V.size.w - right - STEP_OUT && y < V.size.h - foot - STEP_OUT
  }
  /** How far it stands from the middle, px. @param {Thing} one */
  const away = (one) => Math.hypot(one.x - V.middle().x, one.y - V.middle().y)
  const near = () => here().find((one) => one.px > NEAR && away(one) < one.px)

  // Inside a task the others are far away: nobody can be pulled to one, nor can it be pulled to an orbit.
  const reached = () => (task.in() ? [] : order)
  const atHand = line(sky, V, () => reached().flatMap(({ title, mark }) => [title, mark]), sunTitle)
  const pulls = pull(
    atHand,
    carry(sky, V, atHand, { ...crew, shown: () => (task.in() ? [] : crew.shown()) }, () => order, put),
    shift(sky, V, atHand, reached, () => radii, move),
  )
  const hand = hands(
    sky,
    V,
    {
      things: () => (task.in() ? here() : [sun, ...order]),
      press,
      fly,
      toward({ x, y, z }) {
        V.fly(null, { x, y, z, far: Math.max(V.at.far / 3, 260), still: still.matches })
      },
      home: whole,
      back() {
        const one = near()
        const star = task.in()
        if (star && one && one !== star) V.fly(star.at, { ...V.whole(REACH, edges()), usual: true, still: still.matches, ms: IN_MS })
        else if (one && !star) fly(one, V.from(one.radius, STEP_OUT))
        else whole()
      },
      moved,
      pull: pulls,
    },
    close,
    signal,
  )

  /** Whether a planet or a member is meant at a place of the screen. @param {{ x: number, y: number }} q @param {boolean} finger */
  const meant = (q, finger) => !!pulls.under(q, finger) || (task.in() ? here() : [sun, ...order]).some((one) => one.seen && Math.hypot(one.x - q.x, one.y - q.y) < Math.max(LEAST, one.px))
  const decided = said(sky, layer, V, (task) => bodies.get(task), (task) => called(/** @type {Body} */ (bodies.get(task)).task), meant, moved)
  decided.show(chooser?.decisions() ?? true)
  scene.add(decided.object)
  /** The answer of the tasks with which the decisions were asked last. @type {Tasks | null | undefined} */
  let askedWith
  /** What was written over the last picture. @type {ReturnType<typeof setTitles>} */
  let written = []

  const travels = () => !still.matches && !document.hidden && (front || !!behind)

  /** He has done something. */
  function moved() {
    touched = performance.now()
    ask()
  }
  function ask() {
    clearTimeout(timer)
    timer = 0
    if (V.size.w && !document.hidden) frame ||= requestAnimationFrame(draw)
  }

  /** Puts every planet on its way round the sun. @param {number} dt seconds @param {number} [away] how far the rest is from the star he is in */
  function travel(dt, away = task.away()) {
    const glide = still.matches ? 1 : 1 - Math.exp(-dt * 2.5)
    for (const one of order) {
      one.angle += (one.goal.angle - one.angle) * glide
      one.distance += (one.goal.distance - one.distance) * glide
      const angle = one.angle + turned[one.orbit]
      one.at.set(Math.cos(angle) * one.distance, 0, Math.sin(angle) * one.distance)
    }
    const star = task.star()?.at
    // All but the star goes away from it as he flies in.
    if (star) for (const one of order) if (one.at !== star) one.at.sub(star).multiplyScalar(away).add(star)
    sun.at.set(0, 0, 0)
    if (star) sun.at.sub(star).multiplyScalar(away).add(star)
    heaven.sun.position.copy(sun.at)
    sun.seenAt.copy(sun.at)
    if (away === spreads) return
    spreads = away
    floor.fade(Math.max(0, 1 - task.way() * 2))
    heaven.orbits?.(radii.map((radius) => radius * away))
  }
  /** @type {Body | undefined} */
  let company
  /** How far the rest of the space is spread, as last drawn, and the orbits as laid. */
  let spreads = 1
  let radii = [0, 0, 0, 0]

  /** What he is close to, he travels with. */
  function join() {
    company = here().filter((one) => one.seen && one.px > COMPANY).sort((a, b) => away(a) - away(b))[0]
    V.follow(company?.at ?? null)
  }

  /** @param {Thing} thing */
  function look2d(thing) {
    const { x, y, deep, unit } = V.seen(thing.seenAt)
    thing.x = x
    thing.y = y
    thing.px = thing.radius * unit
    const round = thing.px * thing.reach + GONE
    thing.seen = deep > V.eye.near && x > -round && x < V.size.w + round && y > -round && y < V.size.h + round
    return deep
  }

  /** @param {number} now */
  function draw(now) {
    frame = 0
    const gap = now - last
    last = now
    const dt = within(gap / 1000, 0, 0.1)
    const alone = now - touched
    if (travels()) {
      const away = alone > AWAY_MS
      calm += ((away ? 0.25 : 1) - calm) * Math.min(1, dt * (away ? 0.3 : 4))
      clock += dt * calm
      // While he is in a task, the others wait in their places.
      if (!task.star()) laps.forEach((lap, i) => (turned[i] += ((dt * calm) / lap) * 2 * Math.PI))
      heaven.time(clock)
      beat(order, clock)
    }
    travel(travels() ? dt : 0)
    const between = task.step(dt, still.matches, order)
    const flies = V.step(dt) || between
    if (task.in() && !flies && V.at.far > V.whole(REACH, edges()).far * LEAVES) whole()
    const all = [...order, ...task.bodies()]
    const recolours = chooser?.step(dt, still.matches)
    let lively = flies || hand.busy() || !!recolours
    look2d(sun)
    for (const one of all) {
      one.seenAt.copy(one.at).add(one.touch.at)
      one.deep = look2d(one)
      const drawn = one.seen && one.px >= FULL && !one.bare
      one.planet.group.visible = drawn
      if (!drawn) continue
      if (travels() || lively || one.touch.lively()) one.touch.step(dt * calm, one.awake)
      one.seenAt.copy(one.at).add(one.touch.at)
      one.planet.group.position.copy(one.seenAt)
      one.planet.group.updateMatrixWorld()
      one.planet.move(one.touch.state)
      if (one.touch.lively()) lively = true
      if (one === company && one.goal.distance - one.distance > 1) lively = true
    }
    if (!lively) join()
    floor.frame(V.at, renderer.getPixelRatio(), company && { x: company.at.x, z: company.at.z, wide: company.radius * company.reach })
    const lights = all.filter((one) => one.seen).map((one) => ({ at: one.seenAt, px: one.bare ? Math.min(one.px, FULL) : one.px, tone: one.planet.tone, awake: shines(one) }))
    small.frame([...lights, ...task.lights(order, (at) => V.seen(at).unit, shines)], V.eye, V.size.h, clock)
    const balls = [sun, ...all.filter((one) => one.seen && one.px >= FULL)]
    const members = crew.frame(travels() ? dt : 0, still.matches, balls, V.eye, V.size.h, clock)
    const fastest = write(members.drawn)
    pulls.frame()
    if (decided.frame(clock, renderer.getPixelRatio(), sun, written)) lively = true
    if (ready) renderer.render(scene, V.eye)
    if (lively) {
      watch(gap)
      return ask()
    }
    if (blunt) resize()
    if (!travels() || alone > GONE_MS) return
    const close = here().some((one) => one.seen && one.px > NEAR)
    const quick = alone < TOUCHED_MS || members.flies
    const [least, most] = quick ? [PICTURES.touched, PICTURES.most] : [close ? PICTURES.close : PICTURES.rest, PICTURES.close]
    // A member goes about one px from one picture to the next.
    const goes = dt > 0 ? fastest / dt : 0
    const pictures = calm > 0.4 || alone < TOUCHED_MS ? within(goes, least, most) : PICTURES.away
    timer = window.setTimeout(ask, Math.max(0, 1000 / pictures - 10))
  }

  /** Where pictures come late, the next still moment draws with fewer dots. @param {number} gap */
  function watch(gap) {
    if (gap > 1000 || took.push(gap) < 30) return
    const middle = took.sort((a, b) => a - b)[15]
    took = []
    if (middle > SLOW_PICTURE_MS && sharp > 1) {
      sharp = Math.max(1, sharp - 0.25)
      blunt = true
    }
  }

  /** Answers how far the fastest member went since the last picture, px. @param {(Named & { sign?: string, place: string | null, rests: boolean, close: number })[]} fliers the members in the picture */
  function write(fliers) {
    const { w, h } = V.size
    /** @param {Thing} thing */
    const inside = ({ seen, x, y }) => seen && x > 0 && x < w && y > 0 && y < h
    const close = near()
    const focused = document.activeElement
    const discs = here().filter((one) => one.seen).map((one) => ({ one, x: one.x, y: one.y, r: Math.max(one.px, LIGHT) }))
    const worked = new Set(fliers.map(({ place }) => place))
    /** The tasks far away, while the words are the parts'. */
    const gone = task.speaks() ? order.filter((one) => one !== task.in()) : []
    const byDepth = (task.speaks() ? here() : order).toSorted((a, b) => a.deep - b.deep)
    const star = task.speaks() && task.in()
    /** Inside a task the outer parts give way. */
    const first = star ? here().toSorted((a, b) => Math.round(a.at.distanceTo(star.at)) - Math.round(b.at.distanceTo(star.at))) : byDepth
    /** @param {Body} one @returns {Title} */
    const title = (one) => {
      // Outside the ring of those who work on it.
      const round = Math.max(11 * 1.28 + 2, one.px * (one.star ? (task.in() ? 1.6 : ROUND_STAR) : 1.28) + 2, worked.has(one.id) ? RING.px * 0.85 + 10 : 0)
      // Under the planet that he is near, or over its lower edge where the view ends.
      if (one === close) {
        const y = one.y + round
        const spots = [y + 72 > h ? { x: one.x, y: h - 8, up: 1, side: 0 } : { x: one.x, y, up: 0, side: 0 }]
        return { element: one.title, spots, always: true }
      }
      const seen = inside(one)
      const spots = [
        { x: one.x, y: one.y + round, up: 0, side: 0 },
        { x: one.x, y: one.y - Math.max(round, past(one)), up: 1, side: 0 },
        { x: one.x + Math.max(round, past(one)), y: one.y, up: 0.5, side: 1 },
        { x: one.x - round, y: one.y, up: 0.5, side: -1 },
      ]
      const others = [...discs.filter((disc) => disc.one !== one), ...(sun.seen ? [{ x: sun.x, y: sun.y, r: sun.px }] : [])]
      return { element: one.title, spots: seen ? spots : [], discs: others, always: seen && (one.title === focused || one === star) }
    }
    /** The near one's words come first, then the one the keyboard is on, then what waits. @param {Body} one */
    const rank = (one) => (one.id === told ? 8 : 0) + (one === close ? 4 : 0) + (one.title === focused ? 2 : 0) + (one.asks ? 1 : 0)
    const under = Math.min(sun.px, h * 0.3) * 1.12 + 6
    const sunSpots = [
      { x: sun.x, y: sun.y + under, up: 0, side: 0 },
      { x: sun.x, y: sun.y - under, up: 1, side: 0 },
      { x: sun.x + under, y: sun.y, up: 0.5, side: 1 },
      { x: sun.x - under, y: sun.y, up: 0.5, side: -1 },
    ]
    const head = covers()
    const { top } = edges(head)
    const shown = [
      ...spots(byDepth, inside, { right: w - V.room.right, top }),
      { element: sunTitle, spots: inside(sun) ? sunSpots : [], discs, always: true },
      ...first.toSorted((a, b) => rank(b) - rank(a)).map(title),
      ...named(fliers, V),
      ...gone.flatMap(({ title, mark }) => [title, mark].map((element) => ({ element, spots: [] }))),
    ]
    const covered = [...head, ...covers(beside)]
    written = setTitles(shown, covered, star ? AIR : 0)
    decided.write(covered, edges(head))
    const fastest = signed(fliers, V)

    const turn = { cos: Math.cos(V.at.turn), sin: Math.sin(V.at.turn), slant: Math.sin(V.at.slant), flat: Math.cos(V.at.slant) }
    /** @param {Thing} thing */
    const way = ({ at }) => {
      const x = at.x - V.at.x
      const z = at.z - V.at.z
      return { x: x * turn.cos - z * turn.sin, y: (x * turn.sin + z * turn.cos) * turn.slant + V.at.y * turn.flat }
    }
    // From inside a task one arrow leads home.
    const out = (task.star() ? [] : order)
      .filter((one) => !inside(one))
      .map((one) => ({ one, ...way(one) }))
      .sort((a, b) => Number(!!b.one.asks) - Number(!!a.one.asks) || Math.hypot(a.x, a.y) - Math.hypot(b.x, b.y))
      .map(({ one, x, y }) => ({ words: one.asks ? `${called(one.task)} · ${one.asks}` : called(one.task), asks: !!one.asks, x, y, go: () => fly(one) }))
    if (!inside(sun)) out.unshift({ words: `${count.textContent} ${words.textContent}`.trim() || 'Sun', asks: asksAll > 0, ...way(sun), go: () => (task.in() ? whole() : fly(sun)) })
    // The arrows stand in what the card leaves.
    const { left } = V.room
    const taken = [...covered, ...written].map((one) => ({ ...one, x: one.x - left, right: one.right - left }))
    outside.draw(out, { w: V.wide(), h, ...edges(head) }, taken)
    return fastest
  }

  /** The room that one over the space takes. @param {HTMLElement} one */
  function box(one) {
    const { x, y, right, bottom } = one.getBoundingClientRect()
    const { x: left, y: top } = sky.getBoundingClientRect()
    return { x: x - left - 6, y: y - top - 6, right: right - left + 6, bottom: bottom - top + 6 }
  }

  /** @param {Task} task */
  function body(task) {
    const seed = [...task.id].reduce((sum, letter) => (sum * 31 + letter.charCodeAt(0)) % 9973, 7)
    const star = big(task)
    const planet = (star ? look.star : look.planet)({ id: task.id, seed })
    const title = el('button', 'space-title')
    title.type = 'button'
    title.dataset.task = task.id
    title.addEventListener('click', ({ target }) => {
      if (target instanceof Element && target.closest('em')) open(task.id, 'needs')
      else press(one)
    })
    const sign = mark()
    layer.append(title, sign)
    scene.add(planet.group)
    /** @type {Body} */
    const one = {
      id: task.id, task, asks: 0, share: 0, awake: false, title, mark: sign, deep: 0, angle: 0, distance: 0, orbit: 0,
      goal: { angle: 0, distance: 0 }, planet, touch: touch({ radius: planet.radius, seed: seed % 97 }),
      at: new Vector3(), seenAt: new Vector3(), radius: planet.radius, reach: Math.max(1.24, planet.reach), px: 0, x: 0, y: 0, seen: false, painted: false, bare: true, star,
    }
    return one
  }

  /** @param {Body} one */
  function drop(one) {
    if (company === one) company = undefined
    hand.drop(one)
    V.follow(company?.at ?? null)
    one.title.remove()
    one.mark.remove()
    scene.remove(one.planet.group)
    one.planet.close()
    bodies.delete(one.id)
  }

  /** @param {Parts} parts */
  function lay({ tasks, waits }) {
    const shown = tasks?.tasks ?? []
    const all = waiting(waits)
    const now = places(shown.map(({ id, orbit }) => ({ id, orbit, radius: 84, room: 64 })), 1, spread)
    for (const one of [...bodies.values()]) if (!now.at.has(one.id)) drop(one)
    for (const one of shown) {
      const had = bodies.get(one.id)
      if (had && had.star !== big(one)) drop(had)
    }
    order = shown.flatMap((task) => {
      const at = now.at.get(task.id)
      if (!at) return []
      const fresh = !bodies.has(task.id)
      const one = bodies.get(task.id) ?? body(task)
      bodies.set(task.id, one)
      const orbit = ORBITS.findIndex(([name]) => name === task.orbit)
      const before = turned[one.orbit]
      one.orbit = orbit < 0 ? ORBITS.length : orbit
      // On another orbit it starts from where it is now.
      if (!fresh) one.angle += before - turned[one.orbit]
      one.goal = { angle: one.angle + turnTo(one.angle, at.angle), distance: now.rings.get(task.orbit) ?? 0 }
      if (fresh) Object.assign(one, { angle: at.angle, distance: one.goal.distance, goal: { ...one.goal, angle: at.angle } })
      one.task = task
      one.asks = all.filter((wait) => wait.task === task.id).length
      one.share = task.filled ? task.filled.done / task.filled.all : 0
      one.awake = awake(task, one.asks)
      one.planet.part(one.share)
      one.planet.wake(shines(one))
      const share = task.filled ? `${Math.floor(one.share * 100)}%` : 'no plan to count'
      const waits = one.asks ? [el('em', '', `${one.asks} ${one.asks === 1 ? 'waits' : 'wait'} on you`)] : []
      one.title.replaceChildren(el('strong', '', called(task)), el('span', '', share), ...waits)
      one.title.ariaLabel = spoken(task, one.asks)
      marked(one)
      return [one]
    })
    spread = shown.length ? now : undefined
    radii = [...ORBITS.map(([name]) => name), null].map((name) => now.rings.get(name) ?? 0)
    floor.orbits(radii)
    heaven.orbits?.(radii.map((radius) => radius * spreads))
    task.update(order)
    const inner = Math.min(...radii.filter((radius) => radius > 0))
    laps = radii.map((radius) => (radius > 0 ? LAP * (radius / inner) ** 1.5 : LAP))
    outer = shown.some((task) => !task.orbit) ? radii[3] : radii[2]
    V.limit.outer = outer || 1
    limits()
    if (shown.length && !begun && V.size.w > 1) begin()
    travel(0)
    prepare()
  }

  function limits() {
    V.limit.far = Math.max(V.whole(outer || 1, edges()).far * 1.2, outer * 4.5)
  }
  function begin() {
    begun = true
    whole(true)
    const one = order.find(({ id }) => id === carded)
    if (one) fly(one)
  }

  /** Paints and compiles what is new before it is drawn. */
  async function prepare() {
    const fresh = [...order, ...task.bodies()].filter((one) => !one.painted)
    if (!fresh.length) {
      if (ready) ask()
      return
    }
    for (const one of fresh) one.painted = true
    if (!ready) await heaven.paint?.(renderer)
    for (const one of fresh) await one.planet.paint?.(renderer)
    if (!ready) await crew.paint?.()
    if (signal.aborted) return
    await renderer.compileAsync(scene, V.eye)
    if (signal.aborted) return
    for (const one of fresh) one.bare = false
    if (!ready) await warm()
    if (signal.aborted) return
    ready = true
    ask()
  }

  /** Draws each thing once in one dot, the hidden too, one a turn: the first draw with a program keeps the chip busy. */
  async function warm() {
    /** @type {Object3D[]} */
    const parts = []
    scene.traverse((one) => {
      if ('material' in one) parts.push(one)
    })
    for (const part of parts) {
      if (signal.aborted) return
      /** @type {[Object3D, boolean][]} */
      const before = []
      scene.traverse((one) => {
        before.push([one, one.visible])
        one.visible = one === part || !('material' in one)
      })
      renderer.setScissor(0, 0, 1, 1)
      renderer.setScissorTest(true)
      renderer.render(scene, V.eye)
      renderer.setScissorTest(false)
      for (const [one, seen] of before) one.visible = seen
      await rested(renderer)
    }
  }

  function resize() {
    blunt = false
    const { clientWidth: w, clientHeight: h } = sky
    if (!w || !h) return
    V.resize(w, h)
    renderer.setPixelRatio(Math.min(devicePixelRatio, sharp))
    renderer.setSize(w, h)
    limits()
  }
  // Another view hides the space, which then draws nothing.
  const sized = new ResizeObserver(() => {
    if (!sky.clientWidth) {
      cancelAnimationFrame(frame)
      clearTimeout(timer)
      frame = timer = 0
      return
    }
    resize()
    if (order.length && !begun) begin()
    last = performance.now()
    ask()
  })
  sized.observe(sky)

  /** The space travels while its window is in front, and a little longer. */
  function wake() {
    const before = front
    front = document.hasFocus() && !document.hidden
    clearTimeout(behind)
    behind = 0
    if (before && !front && !document.hidden) behind = window.setTimeout(() => { behind = 0 }, BEHIND_MS)
    last = performance.now()
    ask()
  }
  addEventListener('focus', wake, { signal })
  addEventListener('blur', wake, { signal })
  document.addEventListener('visibilitychange', wake, { signal })
  still.addEventListener('change', ask, { signal })
  wake()

  layer.addEventListener(
    'focusin',
    ({ target }) => {
      if (!(target instanceof HTMLElement) || !target.matches(':focus-visible')) return
      const one = target === sunTitle ? sun : here().find(({ title }) => title === target)
      if (!one) return
      if (stands(one)) return ask()
      fly(one, V.at.far)
    },
    { signal },
  )
  renderer.domElement.addEventListener('webglcontextlost', () => lost(renderer.domElement), { signal })

  return {
    update(parts) {
      const { tasks, waits } = parts
      asksAll = waiting(waits).length + (waits?.hidden ?? 0)
      count.textContent = asksAll ? `${asksAll}` : ''
      const wait = asksAll === 1 ? 'waits on you' : 'wait on you'
      words.textContent = !waits ? '' : asksAll ? wait : 'nothing waits on you'
      sunTitle.classList.toggle('space-asks', asksAll > 0)
      none.hidden = !!tasks?.tasks.length
      none.textContent = tasks ? 'No open task.' : tasks === null ? 'The tasks have no answer now.' : 'Reading the tasks…'
      lay(parts)
      crew.update(parts)
      // One mark tells of tasks and decisions, and the page reads the tasks anew when it moves, not too often. With no
      // tasks the page has put away all it read: what may be shown has changed.
      if (tasks !== askedWith) {
        askedWith = tasks
        if (tasks) decided.ask()
        else decided.clear()
      }
      ask()
    },
    live(life) {
      crew.live(life, travels() && performance.now() - touched < GONE_MS)
      // Else the next picture comes by itself, or none is wanted.
      if (still.matches) ask()
    },
    cover(covers, held) {
      if (held) V.stop()
      V.cover(covers, held)
      Object.assign(outside.layer.style, { left: `${covers.left}px`, right: `${covers.right}px` })
      limits()
      moved()
    },
    card(id) {
      carded = id
      const one = begun && order.find((one) => one.id === id)
      if (one) fly(one)
    },
    tell(beat) {
      const first = told === undefined
      told = beat?.task
      sky.classList.toggle('space-telling', !!beat)
      for (const one of order) {
        one.title.toggleAttribute('data-told', one.id === told)
        one.planet.wake(shines(one))
      }
      const planet = order.find(({ id }) => id === told)
      sunTitle.toggleAttribute('data-told', !!beat && !planet)
      // The first beat follows another view, so nobody sees the jump.
      if (beat && (task.in() || !stands(planet ?? sun))) whole(first)
      if (beat) crew.again(beat.acts)
      ask()
    },
    close() {
      off.abort()
      sized.disconnect()
      cancelAnimationFrame(frame)
      clearTimeout(timer)
      clearTimeout(behind)
      task.close()
      for (const one of [...bodies.values()]) drop(one)
      heaven.close()
      small.close()
      decided.close()
      atHand.close()
      crew.close()
      floor.close()
      renderer.dispose()
      if (!renderer.getContext().isContextLost()) renderer.forceContextLoss()
      place.classList.remove('space')
      place.replaceChildren()
      home.remove()
      chooser?.close()
    },
  }
}
