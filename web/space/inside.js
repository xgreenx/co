// The inside of a big task. From afar its parts are small lights round its star; once he flies in, they take their
// places on rings, and everything else moves far away, so that he never leaves the one space.

import { el } from '../dom.js'
import { turnTo, within } from '../map/camera.js'
import { plan } from '../source.js'
import { Vector3 } from '../three/three.js'
import { lines } from './inside/lines.js'
import { arrange, STAR } from './inside/rings.js'
import { mark } from './marks.js'
import { touch } from './touch.js'

/** @import { Scene } from 'three' */
/** @import { PlanRow, Rows, Task } from '../answers.js' */
/** @import { State } from './inside/rings.js' */
/** @import { Light, Look } from './look.js' */
/** @import { Body } from './space.js' */

/** @typedef {{ angle: number, far: number, radius: number }} Place */
/** @typedef {{ id: string, seed: number, state: State, at: Vector3, place: Place, goal: Place, body?: Body }} Part place: round the star, in the space's own length */

/** A task of this many parts is a star of its own. */
const BIG = 10
/** How far from its star the outermost part of a task is, however many there are. */
export const REACH = 110
/** How far away the rest of the space goes. */
const AWAY = 30
const SECONDS = 0.8
/** How fast a part goes to its place. */
const GLIDE = 6
/** From afar: at most so many lights, how far from the star, and how large. */
const LIGHTS = 24
const NEAR = { from: 1.6, wide: 1, radius: 2.2 }
const LEAST = { home: 1.3, inside: 2.5 }
const GOLDEN = Math.PI * (3 - Math.sqrt(5))
/** From this part of the way on the words of the parts are there, more and more. */
const WORDS = 0.5

/** @param {Task} task */
export const big = (task) => (task.filled?.all ?? 0) >= BIG

/** @param {PlanRow} row @param {Map<string | null, PlanRow>} rows @returns {State} */
function stateOf({ state, after, elsewhere }, rows) {
  if (state === 'done' || state === 'held') return state
  const ended = (/** @type {PlanRow['state'] | undefined} */ one) => one === undefined || one === 'done' || one === 'dropped'
  return after.every((id) => ended(rows.get(id)?.state)) && elsewhere.every((one) => ended(one.state)) ? 'free' : 'blocked'
}

/** @param {number} i @param {number} radius of the star @returns {Place} */
const spot = (i, radius) => ({
  angle: i * GOLDEN,
  far: i < LIGHTS ? radius * (NEAR.from + NEAR.wide * Math.sqrt((i + 0.5) / LIGHTS)) : 0,
  radius: i < LIGHTS ? NEAR.radius : 0,
})

/**
 * @param {{ look: Look, layer: HTMLElement, scene: Scene, fly: (one: Body) => void, moved: () => void, fresh: () => void }} of
 *   fresh: there are planets to paint
 */
export function inside({ look, layer, scene, fly, moved, fresh }) {
  const rings = lines()
  scene.add(rings.object)
  /** @type {WeakMap<Body, Part[]>} */
  const all = new WeakMap()
  /** The task he is in, or on his way out of. @type {Body | undefined} */
  let star
  let entered = false
  /** 0 at home, 1 inside. */
  let way = 0
  let scale = 1
  /** How far the rest has gone: at once on the way in, and on the way out it is back before he is. */
  const gone = () => (entered ? 1 - (1 - way) ** 3 : way ** 3)
  /** @type {AbortController | undefined} */
  let reading
  let counted = ''

  /** @param {Body} one */
  function parts(one) {
    const had = all.get(one)
    const { done, all: many } = one.task.filled ?? { done: 0, all: 0 }
    if (one === star && had) return had
    if (had?.length === Math.min(many, LIGHTS) && had.filter(({ state }) => state === 'done').length === share(done, many)) return had
    const now = Array.from({ length: Math.min(many, LIGHTS) }, (_, i) => made(`${i}`, i < share(done, many) ? 'done' : 'free', i, one))
    all.set(one, now)
    return now
  }
  /** Of the lights from afar, so many are done. @param {number} done @param {number} many */
  const share = (done, many) => Math.floor((done / Math.max(many, 1)) * Math.min(many, LIGHTS))

  /** @param {string} id @param {State} state @param {number} i @param {Body} one @returns {Part} */
  function made(id, state, i, one) {
    const place = spot(i, one.planet.radius)
    return { id, seed: [...id].reduce((sum, letter) => (sum * 31 + letter.charCodeAt(0)) % 9973, 7), state, at: new Vector3(), place, goal: { ...place } }
  }

  /** @param {Rows} answer @param {Body} one */
  function lay({ rows }, one) {
    const known = new Map(rows.map((row) => [row.id, row]))
    const shown = rows.flatMap((row) => (row.id !== null && row.state !== 'dropped' ? [{ row, id: row.id, after: row.after, state: stateOf(row, known) }] : []))
    // The lights he saw from afar become the parts: the done ones came first there.
    shown.sort((a, b) => Number(b.state === 'done') - Number(a.state === 'done'))
    const { places, rings: radii, reach } = arrange(shown)
    scale = REACH / reach
    const before = all.get(one) ?? []
    const mine = new Map(before.filter(({ body }) => body).map((part) => [part.id, part]))
    const free = before.filter(({ body }) => !body)
    const now = shown.map(({ row, id, state }, i) => {
      const part = mine.get(id) ?? { ...made(id, state, i, one), ...(free[i] && { place: free[i].place }) }
      const { angle, far, radius } = /** @type {Place} */ (places.get(id))
      part.state = state
      part.goal = { angle: turnTo(part.place.angle, angle) + part.place.angle, far: far * scale, radius: radius * scale }
      if (state !== 'done') part.body ??= body(part, one)
      else if (part.body) drop(part)
      if (part.body) write(part.body, row, state, known)
      return part
    })
    for (const part of before) if (!now.includes(part)) drop(part)
    all.set(one, now)
    rings.lie(radii.map((far) => far * scale))
    fresh()
    moved()
  }

  /** @param {Part} part @param {Body} one @returns {Body} */
  function body({ id, seed, place }, one) {
    const planet = look.planet({ id: `${one.id} ${id}`, seed, lit: one.at })
    const title = el('button', 'space-title space-part')
    title.type = 'button'
    const sign = mark()
    sign.hidden = true
    title.hidden = way <= WORDS
    layer.append(title, sign)
    scene.add(planet.group)
    /** @type {Body} */
    const made = {
      id, task: one.task, asks: 0, share: 0, awake: false, title, mark: sign, deep: 0, angle: 0, distance: 0, orbit: 0,
      goal: { angle: 0, distance: 0 }, planet, touch: touch({ radius: 8, seed: seed % 97 }), at: new Vector3(), seenAt: new Vector3(),
      radius: place.radius, reach: Math.max(1.24, planet.reach), px: 0, x: 0, y: 0, seen: false, painted: false, bare: true, star: false,
    }
    title.addEventListener('click', () => fly(made))
    return made
  }

  /** @param {Body} one @param {PlanRow} row @param {State} state @param {Map<string | null, PlanRow>} known */
  function write(one, row, state, known) {
    one.awake = state === 'held'
    one.planet.part(state === 'held' ? 0.6 : 0.15)
    one.planet.wake(state !== 'blocked')
    const before = row.after.flatMap((id) => {
      const other = known.get(id)
      return other && other.state !== 'done' && other.state !== 'dropped' ? [other.label ?? id] : []
    })
    const waits = before.length > 2 ? `${before.length} parts` : before.join(' and ') || 'another task'
    const says = { done: 'done', held: 'in work', free: 'can begin', blocked: `waits for ${waits}` }[state]
    one.title.replaceChildren(el('strong', '', row.label ?? row.id ?? ''), el('span', '', says))
    one.title.classList.toggle('space-blocked', state === 'blocked')
  }

  /** @param {Part} part */
  function drop(part) {
    if (!part.body) return
    part.body.title.remove()
    part.body.mark.remove()
    scene.remove(part.body.planet.group)
    part.body.planet.close()
    delete part.body
  }

  /** @param {Body} one */
  function read(one) {
    reading?.abort()
    const mine = (reading = new AbortController())
    counted = JSON.stringify(one.task.filled)
    plan(one.task.id, mine.signal).then(
      (answer) => { if (one === star && entered) lay(answer, one) },
      // The next change of the task asks again.
      () => { if (!mine.signal.aborted) counted = '' },
    )
  }

  function empty() {
    for (const part of (star && all.get(star)) ?? []) drop(part)
    if (star) all.delete(star)
    star = undefined
    rings.lie([])
  }

  /** @param {Body} one @param {number} way */
  const starRadius = (one, way) => one.planet.radius + (Math.min(one.planet.radius, STAR * scale) - one.planet.radius) * way

  return {
    /** The task he is in. */
    in: () => (entered ? star : undefined),
    /** The parts that are planets. @returns {Body[]} */
    bodies: () => (star ? (all.get(star) ?? []).flatMap(({ body }) => body ?? []) : []),
    /** Whether the words of the parts are there. */
    speaks: () => way > WORDS,
    way: () => way,
    /** How many times as far from its star the rest of the space is. */
    away: () => AWAY ** gone(),
    star: () => star,
    /** @param {Body} one */
    enter(one) {
      if (entered && star === one) return
      if (star && star !== one) {
        empty()
        way = 0
      }
      const far = gone()
      star = one
      entered = true
      way = 1 - Math.cbrt(1 - far)
      read(one)
    },
    leave() {
      if (!star || !entered) return
      const far = gone()
      entered = false
      way = Math.cbrt(far)
      reading?.abort()
      const { radius } = star.planet
      all.get(star)?.forEach((part, i) => {
        const home = spot(i, radius)
        part.goal = { ...home, angle: part.place.angle + turnTo(part.place.angle, home.angle) }
      })
    },
    /** A task goes, or its count changed. @param {Body[]} order */
    update(order) {
      if (!star) return
      if (!order.includes(star)) {
        entered = false
        way = 0
        empty()
      } else if (entered && counted !== JSON.stringify(star.task.filled)) read(star)
    },
    /** @param {number} dt seconds @param {boolean} still @param {Body[]} order @returns {boolean} whether it is on its way */
    step(dt, still, order) {
      const goal = entered ? 1 : 0
      const before = way
      way = still ? goal : within(way + (Math.sign(goal - way) * dt) / SECONDS, 0, 1)
      if (!entered && way === 0 && star) empty()
      let goes = way !== before
      const glide = still ? 1 : 1 - Math.exp(-dt * GLIDE)
      for (const one of order) {
        if (!one.star) continue
        if (one === star) {
          one.radius = starRadius(one, way)
          one.planet.grow?.(one.radius)
        } else if (one.radius !== one.planet.radius) {
          one.radius = one.planet.radius
          one.planet.grow?.(one.radius)
        }
        if (!one.seen && one !== star) continue
        for (const { at, place, goal, body } of parts(one)) {
          for (const key of /** @type {const} */ (['angle', 'far', 'radius'])) place[key] += (goal[key] - place[key]) * glide
          if (one === star && Math.abs(goal.far - place.far) > 0.2) goes = true
          at.set(one.seenAt.x + Math.cos(place.angle) * place.far, one.seenAt.y, one.seenAt.z + Math.sin(place.angle) * place.far)
          if (!body) continue
          body.at.copy(at)
          body.radius = place.radius
          body.planet.grow?.(place.radius)
          body.title.hidden = way <= WORDS
          body.title.style.setProperty('--come', `${within((way - WORDS) / (1 - WORDS), 0, 1)}`)
        }
      }
      if (star) rings.frame(star.at, way)
      return goes
    },
    /** The parts that are drawn as lights. @param {Body[]} order @param {(at: Vector3) => number} unit px of a length of 1 there @param {(one: Body) => boolean} shines @returns {Light[]} */
    lights(order, unit, shines) {
      return order.filter((one) => one.star && one.seen).flatMap((one) => {
        const least = one === star ? LEAST.home + (LEAST.inside - LEAST.home) * way : LEAST.home
        return parts(one).filter(({ body }) => !body).map(({ at, place, state }) => ({
          at, px: place.radius * unit(at), alone: true, least: place.radius ? least : 0, tone: one.planet.tone, awake: shines(one) && state === 'done',
        }))
      })
    },
    close() {
      reading?.abort()
      empty()
      rings.close()
    },
  }
}
