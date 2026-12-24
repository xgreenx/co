// The owner's decisions as stars. Those of a task stand round its planet and go with it, the rest lie across the whole
// sky, below the orbits. A new one falls in and stays; a press shows its words and its day.

import { day, el } from '../dom.js'
import { read, reading } from '../source.js'
import { AdditiveBlending, BufferAttribute, BufferGeometry, DynamicDrawUsage, Points, ShaderMaterial, Vector3 } from '../three/three.js'
import { colour } from './look/square.js'
import { numbers } from './numbers.js'

/** @import { OwnerSaid, Task } from '../answers.js' */
/** @import { view } from './view.js' */

/** @typedef {{ id: string, at: Vector3, px: number, x: number, y: number, seen: boolean, radius: number }} Home */
/** @typedef {{ said: OwnerSaid, off: Vector3, at: Vector3, bright: number, born: number, x: number, y: number, seen: boolean }} Star born: when it lands, in the seconds of `frame`; 0 for one that was there */
/** @typedef {{ star: Star, from: Vector3 }} Fall */

const MOST = 500
/** Dots of the trail behind one that falls in. */
const TRAIL = 28
const FALLS = 6
const FALL = 1.7
const FLASH = 1.8
/** How far from its planet one may stand, in the space's own length, and how far the rest lie. */
const ROUND = 320
const WIDE = 3400
/** The light of a task's star from afar, against one close by. */
const FAINT = 1.15
/** From this many px a pointer means a star. */
const MOUSE = 14
const FINGER = 22
const PRESS = 6

const mix = (/** @type {number} */ a, /** @type {number} */ b, /** @type {number} */ k) => a + (b - a) * k

/** A number that follows from an id, so a star keeps its place on every device. @param {string} id */
const seed = (id) => [...id].reduce((sum, letter) => (sum * 31 + letter.charCodeAt(0)) % 2147483629, 7) + 1

const spot = new Vector3()

/**
 * @param {HTMLElement} sky what hears the pointer
 * @param {HTMLElement} layer where its words stand
 * @param {ReturnType<typeof view>} V
 * @param {(task: string) => Home | undefined} home
 * @param {(task: string) => string} called
 * @param {() => void} moved something has to be drawn
 */
export function said(sky, layer, V, home, called, moved) {
  const off = new AbortController()
  const { signal } = off
  const all = MOST + FALLS * TRAIL
  const place = new BufferAttribute(new Float32Array(all * 3), 3).setUsage(DynamicDrawUsage)
  const light = new BufferAttribute(new Float32Array(all * 2), 2).setUsage(DynamicDrawUsage)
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

  /** @param {OwnerSaid} one @returns {Star} */
  function star(one) {
    const number = numbers(seed(one.id))
    // The first numbers of near seeds are near each other.
    number()
    number()
    const angle = number() * 2 * Math.PI
    const its = one.task ? home(one.task) : undefined
    const far = its ? its.radius * 1.35 + ROUND * number() ** 1.15 : mix(300, WIDE, Math.sqrt(number()))
    const deep = its ? mix(10, 380, number() ** 1.5) : mix(700, 2600, number())
    return { said: one, off: new Vector3(Math.cos(angle) * far, -deep, Math.sin(angle) * far), at: new Vector3(), bright: 1, born: 0, x: 0, y: 0, seen: false }
  }

  /** @param {OwnerSaid[]} list the newest first */
  function lay(list) {
    const known = new Map(stars.map((one) => [one.said.id, one]))
    stars = list.slice(0, MOST).map((one, i) => {
      const before = known.get(one.id)
      const made = before ?? star(one)
      made.said = one
      // The newer, the brighter; one that another replaced only glimmers.
      made.bright = (one.replaced_by ? 0.4 : 1) * mix(1, 0.5, i / list.length)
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

  /** @param {{ clientX: number, clientY: number }} event @param {number} reach */
  function under({ clientX, clientY }, reach) {
    const { x: left, y: top } = sky.getBoundingClientRect()
    const x = clientX - left
    const y = clientY - top
    let best = /** @type {Star | undefined} */ (undefined)
    for (const one of shown ? stars : []) {
      const away = one.seen ? Math.hypot(one.x - x, one.y - y) : reach
      if (away < reach) {
        best = one
        reach = away
      }
    }
    return best
  }
  /** Whether the pointer is over the picture itself, with no planet there. @param {Event} event */
  const free = ({ target }) => target instanceof HTMLCanvasElement && !sky.classList.contains('space-over')
  /** Where a press on the picture began, and the star there. @type {{ x: number, y: number, star: Star | undefined } | undefined} */
  let down
  // The sky holds the pointer from then on, so the end of the press no longer says what it was on.
  sky.addEventListener('pointerdown', (event) => {
    const { target, clientX: x, clientY: y, pointerType, button } = event
    const star = free(event) ? under(event, pointerType === 'touch' ? FINGER : MOUSE) : undefined
    down = target instanceof HTMLCanvasElement && !button ? { x, y, star } : undefined
  }, { signal, capture: true })
  sky.addEventListener('pointermove', (event) => {
    const one = event.pointerType !== 'touch' && !event.buttons && free(event) ? under(event, MOUSE) : undefined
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

  return {
    object,
    /** Something may have been decided since. */
    ask: () => asked.again(),
    /** @param {boolean} on */
    show(on) {
      shown = on
      object.visible = on
      if (!on) show(undefined)
      moved()
    },
    /** @param {number} seconds @param {number} dots a px @returns {boolean} whether the next picture is wanted at once */
    frame(seconds, dots) {
      clock = seconds
      if (!shown) return false
      uniforms.dots.value = dots
      stars.forEach((one, i) => {
        const { said, off, at, bright, born } = one
        const its = said.task ? home(said.task) : undefined
        at.copy(off)
        if (its) at.add(spot.set(its.at.x, 0, its.at.z))
        const { x, y, deep, unit } = V.seen(at)
        uniforms.tall.value = unit * Math.abs(deep)
        Object.assign(one, { x, y, seen: deep > V.eye.near && x > 0 && y > 0 && x < V.size.w && y < V.size.h })
        // Close to a small planet it stays dark, so that a planet and its words stand alone.
        const by = its && its.px < 60 ? Math.hypot(x - its.x, y - its.y) - its.px * 1.2 : 99
        const clear = Math.min(1, Math.max(0, by / 26))
        const near = Math.min(1, Math.max(0, (unit - 0.35) / 2))
        const age = seconds - born
        const flash = born && age >= 0 ? Math.exp((-age * 3) / FLASH) : 0
        const twinkle = still.matches ? 1 : 1 + 0.14 * Math.sin(seconds * (0.5 + 0.5 * ((off.x * 0.37) % 1)) + off.z)
        const chosen = one === over || one === open
        const b = born && age < 0 ? 0 : chosen ? 1.5 : clear * bright * mix(FAINT, 1, near) * twinkle + flash * 1.2
        place.setXYZ(i, at.x, at.y, at.z)
        light.setXY(i, b, (chosen ? 1.5 : 1) * (1 + flash * 1.4))
      })
      let count = stars.length
      falls = falls.filter(({ star }) => seconds < star.born)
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
      if (open) {
        const left = open.x + 18 + words.offsetWidth < V.size.w ? open.x + 18 : open.x - 18 - words.offsetWidth
        const top = Math.min(Math.max(8, open.y - 20), V.size.h - words.offsetHeight - 8)
        words.style.transform = `translate(${Math.round(Math.max(8, left))}px, ${Math.round(top)}px)`
        words.style.visibility = open.seen ? '' : 'hidden'
      }
      return falls.length > 0 || stars.some(({ born }) => born && seconds - born < FLASH)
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
