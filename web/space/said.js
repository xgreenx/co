// The owner's decisions as stars. Those of a task stand round its planet and go with it, the rest lie across the whole
// sky, below the orbits. A new one falls in and stays; a press shows its words and its day.

import { day, el } from '../dom.js'
import { within } from '../map/camera.js'
import { read, reading } from '../source.js'
import { AdditiveBlending, BufferAttribute, BufferGeometry, DynamicDrawUsage, Points, ShaderMaterial, Vector3 } from '../three/three.js'
import { colour } from './look/square.js'
import { DUST } from './look/stones.js'
import { numbers, seed } from './numbers.js'

/** @import { OwnerSaid } from '../answers.js' */
/** @import { Box } from './titles.js' */
/** @import { view } from './view.js' */

/** @typedef {{ id: string, at: Vector3, px: number, x: number, y: number, seen: boolean, radius: number }} Home */
/** @typedef {{ said: OwnerSaid, homed: boolean, off: Vector3, at: Vector3, bright: number, born: number, first: boolean, come: number, x: number, y: number, seen: boolean }} Star homed: placed round its task's planet; born: when it lands, in the seconds of `frame`; 0 for one that was there; first: seen from afar too; come: how much of it is there, 0 to 1 */
/** @typedef {{ star: Star, from: Vector3 }} Fall */

const MOST = 500
/** Dots of the trail behind one that falls in. */
const TRAIL = 72
const FALLS = 4
/** All that floats has 3,000 points in one picture; the dust takes its share first. */
const POINTS = 3000 - DUST
const FALL = 1.7
const FLASH = 1.8
/** How far from its planet one may stand, in the space's own length, and how far the rest lie. */
const ROUND = 320
const WIDE = 3400
/** From afar the newest of each task are seen, and the newest of the rest. */
const NEWEST = 3
const NEWEST_OF_REST = 10
/** The others come between these two, as many times closer than the farthest he can go; each takes about so long. */
const COMES = [2, 4]
const COMES_S = 1.2
/** The size of a star seen from afar, against one close by. */
const LARGER = 1.35
/** What stands over the space keeps a star's light this far off, px. */
const CLEAR = 12
/** From this many px a pointer means a star. */
const MOUSE = 24
const FINGER = 44
/** Between a star and its words. */
const BESIDE = 18
const PRESS = 6

/** From 0 at `a` to 1 at `b`, slow at both. @param {number} a @param {number} b @param {number} x */
function ease(a, b, x) {
  const k = within((x - a) / (b - a), 0, 1)
  return k * k * (3 - 2 * k)
}
const mix = (/** @type {number} */ a, /** @type {number} */ b, /** @type {number} */ k) => a + (b - a) * k

const spot = new Vector3()

/**
 * @param {HTMLElement} sky what hears the pointer
 * @param {HTMLElement} layer where its words stand
 * @param {ReturnType<typeof view>} V
 * @param {(task: string) => Home | undefined} home
 * @param {(task: string) => string} called
 * @param {(at: { x: number, y: number }, finger: boolean) => boolean} taken whether a planet or a member is meant there
 * @param {() => void} moved something has to be drawn
 */
export function said(sky, layer, V, home, called, taken, moved) {
  const off = new AbortController()
  const { signal } = off
  const place = new BufferAttribute(new Float32Array(POINTS * 3), 3).setUsage(DynamicDrawUsage)
  const light = new BufferAttribute(new Float32Array(POINTS * 2), 2).setUsage(DynamicDrawUsage)
  const geometry = new BufferGeometry()
  geometry.setAttribute('position', place)
  geometry.setAttribute('light', light)
  const uniforms = { dots: { value: 1 }, tall: { value: 1 }, tone: { value: colour('#ffc061') } }
  const object = new Points(
    geometry,
    new ShaderMaterial({
      transparent: true,
      depthWrite: false,
      blending: AdditiveBlending,
      uniforms,
      // light: how bright, and how large against the usual. From afar a warm dot, close by a point with four fine rays.
      vertexShader: `
attribute vec2 light;
varying float bright, wide, near;
uniform float dots, tall;
void main() {
  vec4 e = modelViewMatrix * vec4(position, 1.);
  gl_Position = projectionMatrix * e;
  float unit = tall / -e.z, core = clamp(3.4 * unit, 4.6, 9.) * light.y;
  near = smoothstep(.35, 2.4, unit);
  bright = light.x;
  wide = core * 9.;
  gl_PointSize = wide * dots;
}`,
      fragmentShader: `
varying float bright, wide, near;
uniform vec3 tone;
void main() {
  vec2 q = (gl_PointCoord - .5) * wide, a = abs(q);
  float r = length(q), core = wide / 9., thin = min(a.x, a.y), far = max(a.x, a.y);
  float body = exp(-r * r / (core * core * .16)), halo = exp(-r * 1.9 / core) * .32;
  float ray = exp(-thin * thin * 2.2) * exp(-far * 1.25 / core) * mix(.18, .75, near);
  float l = (body + halo + ray) * bright * (1. - smoothstep(wide * .36, wide * .5, r));
  gl_FragColor = vec4(mix(tone, vec3(1., .93, .78), min(1., body * mix(.45, .85, near))) * l, l);
}`,
    }),
  )
  object.frustumCulled = false
  object.renderOrder = -8

  /** @type {Star[]} */
  let stars = []
  /** @type {Fall[]} */
  let falls = []
  /** @type {Star | undefined} */
  let over
  /** @type {Star | undefined} */
  let open
  let clock = 0
  let first = true
  let shown = true
  const words = el('div', 'space-said')
  words.hidden = true
  layer.append(words)

  /** Where one stands against its planet, or against the sun. @param {OwnerSaid} one @param {Home | undefined} its */
  function placed(one, its) {
    const number = numbers(seed(one.id))
    // The first numbers of near seeds are near each other.
    number()
    number()
    const angle = number() * 2 * Math.PI
    const far = its ? its.radius * 1.35 + ROUND * number() ** 1.15 : mix(300, WIDE, Math.sqrt(number()))
    const deep = its ? mix(10, 380, number() ** 1.5) : mix(700, 2600, number())
    return { homed: !!its, off: new Vector3(Math.cos(angle) * far, -deep, Math.sin(angle) * far) }
  }

  /** @param {OwnerSaid[]} list the newest first */
  function lay(list) {
    const known = new Map(stars.map((one) => [one.said.id, one]))
    /** @type {Map<string | null, number>} */
    const counts = new Map()
    stars = list.slice(0, MOST).map((one, i) => {
      const before = known.get(one.id)
      const its = one.task && home(one.task) ? one.task : null
      const made = before ?? { said: one, ...placed(one, its ? home(its) : undefined), at: new Vector3(), bright: 1, born: 0, first: false, come: 0, x: 0, y: 0, seen: false }
      made.said = one
      // The newer, the brighter; one that another replaced only glimmers.
      made.bright = (one.replaced_by ? 0.4 : 1) * mix(1, 0.5, i / list.length)
      const count = counts.get(its) ?? 0
      made.first = !one.replaced_by && count < (its ? NEWEST : NEWEST_OF_REST)
      if (!one.replaced_by) counts.set(its, count + 1)
      if (!before && !first && !still.matches && falls.length < FALLS) {
        made.born = clock + FALL
        falls.push({ star: made, from: spot.set(i % 2 ? 0.34 : -0.34, 0.24, 0.1).applyQuaternion(V.eye.quaternion).clone() })
      }
      return made
    })
    first = false
    if (open && !stars.includes(open)) show(undefined)
    moved()
  }
  const still = matchMedia('(prefers-reduced-motion: reduce)')
  const asked = reading((signal) => read('page.decisions', signal), ({ decisions }) => lay(decisions))

  /** @param {Star | undefined} one */
  function show(one) {
    open = one
    words.hidden = !one
    if (!one) return
    const { said } = one
    const about = [day(said.day), said.task && home(said.task) ? called(said.task) : ''].filter(Boolean).join(' · ')
    words.replaceChildren(el('time', '', about), el('p', '', said.words ?? said.settles ?? 'Its words are not shown here.'))
    if (said.replaced_by) words.append(el('span', 'quiet', 'A later one holds instead.'))
  }

  /** The star that a pointer on the picture itself means. @param {PointerEvent} event */
  function under({ clientX, clientY, pointerType, target }) {
    const finger = pointerType === 'touch'
    const { x: left, y: top } = sky.getBoundingClientRect()
    const q = { x: clientX - left, y: clientY - top }
    return target instanceof HTMLCanvasElement && !taken(q, finger) ? near(q, finger) : undefined
  }
  /** The nearest star in reach of a place of the screen. @param {{ x: number, y: number }} q @param {boolean} finger */
  function near(q, finger) {
    if (!shown) return
    let best = /** @type {Star | undefined} */ (undefined)
    let reach = finger ? FINGER : MOUSE
    for (const one of stars) {
      const away = one.seen ? Math.hypot(one.x - q.x, one.y - q.y) : reach
      if (away < reach) {
        best = one
        reach = away
      }
    }
    return best
  }
  /** Where a press on the picture began, and the star there. @type {{ x: number, y: number, star: Star | undefined } | undefined} */
  let down
  // The sky holds the pointer from then on, so the end of the press no longer says what it was on.
  sky.addEventListener('pointerdown', (event) => {
    const { target, clientX: x, clientY: y, button } = event
    down = target instanceof HTMLCanvasElement && !button ? { x, y, star: under(event) } : undefined
  }, { signal, capture: true })
  sky.addEventListener('pointermove', (event) => {
    const one = event.pointerType !== 'touch' && !event.buttons ? under(event) : undefined
    if (one === over) return
    over = one
    sky.classList.toggle('space-star', !!one)
    moved()
  }, { signal })
  sky.addEventListener('pointerup', ({ clientX, clientY }) => {
    if (!down || Math.hypot(clientX - down.x, clientY - down.y) >= PRESS) return
    show(down.star)
    moved()
  }, { signal })
  sky.addEventListener('keydown', (event) => {
    if (event.key !== 'Escape' || !open) return
    show(undefined)
    event.stopImmediatePropagation()
    moved()
  }, { signal, capture: true })

  /** How much of a star's light is let through at a place of the screen: none before the sun, a small planet or words. @param {number} x @param {number} y @param {Home | undefined} its @param {{ x: number, y: number, px: number }} sun @param {Box[]} words */
  function clear(x, y, its, sun, words) {
    let far = Math.hypot(x - sun.x, y - sun.y) - sun.px * 1.1
    if (its && its.px < 60) far = Math.min(far, Math.hypot(x - its.x, y - its.y) - its.px * 1.2)
    for (const box of words) far = Math.min(far, Math.hypot(Math.max(box.x - x, 0, x - box.right), Math.max(box.y - y, 0, y - box.bottom)))
    return within(far / CLEAR, 0, 1)
  }

  return {
    object,
    /** Whether a star is in reach. @param {{ x: number, y: number }} q @param {boolean} finger */
    near: (q, finger) => !!near(q, finger),
    /** Puts the words of the open star beside it, where nothing else stands. @param {Box[]} over @param {{ top: number, foot: number }} edges how far what stays over the space reaches in */
    write(over, { top, foot }) {
      if (!open) return
      const { x, y } = open
      const { offsetWidth: w, offsetHeight: h } = words
      const [least, most] = [V.room.left + 8, V.size.w - V.room.right - w - 8]
      const [high, low] = [top + 8, V.size.h - foot - h - 8]
      const beside = within(y - 20, high, low)
      const middle = within(x - w / 2, least, most)
      /** Whether nothing else stands there. @param {number[]} place */
      const fits = ([a, b]) => a >= least && a <= most && b >= high && b <= low && over.every((box) => a >= box.right || a + w <= box.x || b >= box.bottom || b + h <= box.y)
      const spots = [[x + BESIDE, beside], [x - BESIDE - w, beside], [middle, y + BESIDE], [middle, y - BESIDE - h]]
      // Low on a narrow screen what stands at its edge can reach over all four: then above that.
      const above = Math.min(low, ...over.filter((box) => box.y > high + h).map((box) => box.y - h - 8))
      const [a, b] = spots.find(fits) ?? [middle, above]
      words.style.transform = `translate(${Math.round(a)}px, ${Math.round(b)}px)`
      words.style.visibility = x > 0 && y > 0 && x < V.size.w && y < V.size.h ? '' : 'hidden'
    },
    /** Something may have been decided since. */
    ask: () => asked.again(),
    /** Forgets them all. */
    clear() {
      asked.stop()
      stars = []
      falls = []
      first = true
      over = undefined
      sky.classList.remove('space-star')
      show(undefined)
      moved()
    },
    /** @param {boolean} on */
    show(on) {
      shown = on
      object.visible = on
      if (!on) show(undefined)
      moved()
    },
    /**
     * @param {number} seconds
     * @param {number} dots a px
     * @param {{ x: number, y: number, px: number }} sun
     * @param {Box[]} words what is written over the space
     * @returns {boolean} whether the next picture is wanted at once
     */
    frame(seconds, dots, sun, words) {
      const dt = Math.max(0, seconds - clock)
      clock = seconds
      if (!shown) return false
      uniforms.dots.value = dots
      falls = falls.filter(({ star }) => seconds < star.born)
      // The newest come first in the list, and those over the number are neither drawn nor pressed.
      const room = POINTS - falls.length * TRAIL
      let count = 0
      let comes = false
      for (const one of stars) {
        const { said, at, bright, born } = one
        const its = said.task ? home(said.task) : undefined
        // Its task came onto the map or left it.
        if (one.homed !== !!its) Object.assign(one, placed(said, its))
        const { off } = one
        at.copy(off)
        if (its) at.add(spot.set(its.at.x, 0, its.at.z))
        const { x, y, deep, unit } = V.seen(at)
        uniforms.tall.value = unit * Math.abs(deep)
        const chosen = one === over || one === open
        const goal = one.first || born || chosen ? 1 : ease(COMES[0], COMES[1], V.limit.far / Math.max(deep, 1))
        one.come = still.matches ? goal : one.come + Math.max(-dt / COMES_S, Math.min(dt / COMES_S, goal - one.come))
        if (one.come !== goal) comes = true
        const inside = deep > V.eye.near && x > 0 && y > 0 && x < V.size.w && y < V.size.h
        const free = count < room && inside && one.come > 0 ? clear(x, y, its, sun, words) : 0
        Object.assign(one, { x, y, seen: free * one.come > 0.5 })
        if (!free || (born && seconds < born)) continue
        const near = within((unit - 0.35) / 2, 0, 1)
        const age = seconds - born
        const flash = born ? Math.exp((-age * 3) / FLASH) : 0
        const twinkle = still.matches ? 1 : 1 + 0.14 * Math.sin(seconds * (0.5 + 0.5 * ((off.x * 0.37) % 1)) + off.z)
        const lit = chosen ? 1.5 : bright * twinkle + flash * 1.2
        place.setXYZ(count, at.x, at.y, at.z)
        light.setXY(count++, free * one.come * lit, (chosen ? 1.5 : 1) * (1 + flash * 1.4) * (one.first ? mix(LARGER, 1, near) : 1))
      }
      for (const { star, from } of falls) {
        const share = Math.min(1, ((seconds - star.born + FALL) / FALL) * 1.12)
        const far = V.eye.position.distanceTo(star.at)
        for (let j = 0; j < TRAIL; j++) {
          const on = 1 - Math.max(0, share - (0.2 * j) / TRAIL) ** 1.35
          place.setXYZ(count, star.at.x + from.x * far * on, star.at.y + from.y * far * on, star.at.z + from.z * far * on)
          light.setXY(count++, (1 - j / TRAIL) ** 2, 1.3 - j / TRAIL)
        }
      }
      place.needsUpdate = light.needsUpdate = true
      geometry.setDrawRange(0, count)
      return falls.length > 0 || comes || stars.some(({ born }) => born && seconds - born < FLASH)
    },
    close() {
      off.abort()
      asked.stop()
      words.remove()
      geometry.dispose()
      object.material.dispose()
    },
  }
}
