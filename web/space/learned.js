// What the members learned, as crystals in a loose belt outside the orbits. One whose note was used lately glows, one
// long unused is dull; it flares up at the use. A press opens the notes.

import { read, reading } from '../source.js'
import {
  BufferAttribute, CustomBlending, DynamicDrawUsage, InstancedBufferAttribute, InstancedBufferGeometry, Mesh, OneFactor,
  OneMinusSrcAlphaFactor, ShaderMaterial, Vector3,
} from '../three/three.js'
import { numbers, seed } from './numbers.js'

/** @import { LiveNote } from '../answers.js' */
/** @import { view } from './view.js' */

/** @typedef {{ note: LiveNote, turn: number, far: number, high: number, size: number, glow: number, flares: number }} Crystal turn: its place round the sun; far: from it, against the outermost orbit; flares: when it was seen to be used, in the seconds of `frame` */

/** The last used are shown. */
const MOST = 160
/** Where the belt lies, against the outermost orbit, and half its height. */
const FROM = 1.16
const BROAD = 0.42
const HIGH = 0.09
/** Radians a second at the belt's inner edge. */
const TURNS = 0.006
/** A note's light halves in so many days without use. */
const HALF_DAYS = 3
const FLARE = 5
const DAY_MS = 86_400_000
/** From this many px a pointer means a crystal: less than a star, since they lie close. */
const MOUSE = 14
const FINGER = 22
/** A press that went further was a turn of the view, px. */
const PRESS = 6

/**
 * A six-sided rod with two points, one unit from its middle to a point, and a square for the light round it.
 * `edge` is 0 on the edge across from each corner; on the seam within a side it stays 1. The square has -1.
 */
function rod() {
  /** @type {number[]} */
  const position = []
  /** @type {number[]} */
  const edge = []
  /** @param {number[][]} corners @param {number} [seam] the corner across from it */
  const face = (corners, seam) => corners.forEach((corner, i) => {
    position.push(...corner)
    edge.push(...[0, 1, 2].map((k) => Number(k === i || k === seam)))
  })
  const ring = (/** @type {number} */ y, /** @type {number} */ r) => Array.from({ length: 6 }, (_, i) => [Math.cos((i * Math.PI) / 3) * r, y, Math.sin((i * Math.PI) / 3) * r])
  const [up, low] = [ring(0.42, 0.3), ring(-0.62, 0.24)]
  for (let i = 0; i < 6; i++) {
    const next = (i + 1) % 6
    face([up[i], [0.05, 1, 0], up[next]])
    face([low[i], up[i], up[next]], 1)
    face([low[i], up[next], low[next]], 2)
    face([low[i], low[next], [-0.04, -1, 0]])
  }
  for (const corner of [[-1, -1, 0], [1, -1, 0], [1, 1, 0], [-1, -1, 0], [1, 1, 0], [-1, 1, 0]]) {
    position.push(...corner)
    edge.push(-1, -1, -1)
  }
  return { position: new BufferAttribute(new Float32Array(position), 3), edge: new BufferAttribute(new Float32Array(edge), 3) }
}

const spot = new Vector3()

/**
 * @param {HTMLElement} sky what hears the pointer
 * @param {ReturnType<typeof view>} V
 * @param {(at: { x: number, y: number }, finger: boolean) => boolean} taken whether something else is meant there
 * @param {() => void} opens what a press does
 * @param {() => void} moved something has to be drawn
 */
export function learned(sky, V, taken, opens, moved) {
  const off = new AbortController()
  const { signal } = off
  const still = matchMedia('(prefers-reduced-motion: reduce)')
  const geometry = new InstancedBufferGeometry()
  const { position, edge } = rod()
  geometry.setAttribute('position', position)
  geometry.setAttribute('edge', edge)
  /** Turn, distance, height and size. */
  const place = new InstancedBufferAttribute(new Float32Array(MOST * 4), 4)
  const light = new InstancedBufferAttribute(new Float32Array(MOST), 1).setUsage(DynamicDrawUsage)
  geometry.setAttribute('place', place)
  geometry.setAttribute('light', light)
  geometry.instanceCount = 0
  const uniforms = { time: { value: 0 }, ring: { value: 1 }, unit: { value: 1 } }
  const object = new Mesh(
    geometry,
    new ShaderMaterial({
      uniforms,
      transparent: true,
      depthWrite: false,
      // The glass covers what is behind it in part, the light round it only adds.
      blending: CustomBlending,
      blendSrc: OneFactor,
      blendDst: OneMinusSrcAlphaFactor,
      // unit: the px of one length at a distance of one. From afar a crystal keeps the size at which it still has a form.
      vertexShader: `
attribute vec4 place;
attribute vec3 edge;
attribute float light;
uniform float time, ring, unit;
varying vec3 w, own, side_, from;
varying float glow, px;
vec3 about(vec3 v, vec3 a, float r) { return v * cos(r) + cross(a, v) * sin(r) + a * dot(a, v) * (1. - cos(r)); }
void main() {
  float far = ring * place.y, turn = place.x + time * ${TURNS} * pow(${FROM} / place.y, 1.5);
  vec3 mid = vec3(cos(turn) * far, ring * place.z, sin(turn) * far);
  vec3 axis = normalize(vec3(sin(place.x * 31.), .6 + .4 * sin(place.x * 17.), cos(place.x * 23.)));
  vec4 seen = viewMatrix * vec4(mid, 1.);
  float one = unit / max(1., -seen.z), size = max(place.w, mix(4.5, 6.5, min(light, 1.)) / one);
  // Four shapes: a needle, a rod, a stout one, and one with a long point. x: how thick, y: how long its sides, z: the whole.
  float kind = fract(place.x * 97.) * 4.;
  vec3 shape = kind < 1. ? vec3(.62, 1.2, 1.25) : kind < 2. ? vec3(1., 1., 1.) : kind < 3. ? vec3(1.45, .8, .72) : vec3(1.05, .3, 1.05);
  own = vec3(position.x * shape.x, abs(position.y) > .9 ? position.y : position.y * shape.y, position.z * shape.x) * shape.z;
  px = size * one;
  side_ = edge;
  glow = light;
  from = about(own, axis, place.x * 40. + time * .11 * sin(place.x * 11.));
  w = mid + from * size;
  gl_Position = projectionMatrix * (edge.x < 0. ? seen + vec4(position.xy * size * (.9 + .8 * light), 0., 0.) : viewMatrix * vec4(w, 1.));
  if (edge.x < 0.) own = position;
  // One without light has none round it.
  if (edge.x < 0. && light < .08) gl_Position = vec4(2., 2., 2., 1.);
}`,
      fragmentShader: `
varying vec3 w, own, side_, from;
varying float glow, px;
void main() {
  float live = min(glow, 1.), more = max(glow - 1., 0.);
  vec3 tone = mix(vec3(.36, .5, .78), vec3(.14, .95, .72), smoothstep(0., .5, live));
  if (side_.x < 0.) {
    float r = length(own.xy);
    gl_FragColor = vec4(tone * (exp(-r * r * 7.) - exp(-7.)) * step(r, 1.) * (.16 * live + .5 * more), 0.);
  } else {
    vec3 n = normalize(cross(dFdx(w), dFdy(w))), eye = normalize(cameraPosition - w), sun = normalize(-w);
    // The body bulges out everywhere, so a face looks away from its middle.
    if (dot(n, from) < 0.) n = -n;
    vec3 face = normalize(cross(dFdx(own), dFdy(own)));
    if (dot(face, own) < 0.) face = -face;
    float lit = max(dot(n, sun), 0.), rim = pow(1. - max(dot(n, eye), 0.), 2.), shine = pow(max(dot(reflect(-sun, n), eye), 0.), 10.);
    // Each face has a grey of its own, as cut glass has.
    float cut = .55 + .45 * sin(dot(face, vec3(5.1, 2.3, 7.7)));
    vec3 d = side_ / max(fwidth(side_), vec3(1e-5));
    float line = (1. - smoothstep(.3, 1.5, min(d.x, min(d.y, d.z)))) * smoothstep(8., 20., px) * smoothstep(.1, .7, dot(normalize(from), sun));
    float along = smoothstep(-1., 1., own.y);
    vec3 dark = tone * (.03 + .2 * lit * lit + .07 * cut * along + .05 * rim) + vec3(.7, .85, 1.) * (.3 * shine + .3 * line);
    vec3 lamp = tone * (.1 + .34 * cut + .3 * lit) + vec3(.6, 1., .9) * (.22 * exp(-dot(own, own) * 5.) + .3 * shine + .35 * line);
    gl_FragColor = vec4(mix(dark, lamp, smoothstep(0., .6, live)) * (1. + more), mix(.6, .85, live));
  }
  #include <colorspace_fragment>
}`,
    }),
  )
  object.frustumCulled = false

  /** @type {Crystal[]} */
  let crystals = []
  let clock = 0
  let shown = true
  let first = true

  /** @param {LiveNote[]} notes */
  function lay(notes) {
    const known = new Map(crystals.map((one) => [one.note.id, one]))
    const used = (/** @type {LiveNote} */ { shown, since }) => Date.parse(shown.last ?? since)
    crystals = notes.toSorted((a, b) => used(b) - used(a)).slice(0, MOST).map((note) => {
      const before = known.get(note.id)
      const number = numbers(seed(note.id))
      number()
      number()
      const [turn, far, high, size] = [number() * 2 * Math.PI, FROM + BROAD * number() ** 1.3, HIGH * (number() + number() - 1), 7 + 13 * number() ** 2]
      const glow = note.shown.last ? 0.5 ** ((Date.now() - used(note)) / DAY_MS / HALF_DAYS) : 0
      const fresh = !first && before && note.shown.last !== before.note.shown.last
      return { note, turn, far, high, size, glow, flares: fresh ? clock : (before?.flares ?? -Infinity) }
    })
    first = false
    crystals.forEach(({ turn, far, high, size }, i) => place.setXYZW(i, turn, far, high, size))
    place.needsUpdate = true
    geometry.instanceCount = crystals.length
    moved()
  }
  /** Whether a pointer on the picture itself means a crystal. @param {PointerEvent} event */
  function under({ clientX, clientY, pointerType, target }) {
    const finger = pointerType === 'touch'
    const { x: left, y: top } = sky.getBoundingClientRect()
    const q = { x: clientX - left, y: clientY - top }
    if (!shown || !(target instanceof HTMLCanvasElement) || !crystals.length || taken(q, finger)) return false
    const reach = finger ? FINGER : MOUSE
    const [time, ring] = [uniforms.time.value, uniforms.ring.value]
    return crystals.some(({ turn, far, high }) => {
      const now = turn + time * TURNS * (FROM / far) ** 1.5
      const { x, y, deep } = V.seen(spot.set(Math.cos(now) * far * ring, high * ring, Math.sin(now) * far * ring))
      return deep > V.eye.near && Math.hypot(x - q.x, y - q.y) < reach
    })
  }
  /** Where a press on a crystal began. @type {{ x: number, y: number } | undefined} */
  let down
  // The sky holds the pointer from then on, so the end of the press no longer says what it was on.
  sky.addEventListener('pointerdown', (event) => {
    down = !event.button && under(event) ? { x: event.clientX, y: event.clientY } : undefined
  }, { signal, capture: true })
  sky.addEventListener('pointermove', (event) => {
    sky.classList.toggle('space-crystal', event.pointerType !== 'touch' && !event.buttons && under(event))
  }, { signal })
  sky.addEventListener('pointerup', ({ clientX, clientY }) => {
    if (down && Math.hypot(clientX - down.x, clientY - down.y) < PRESS) opens()
  }, { signal })

  const asked = reading((signal) => read('page.notes', signal), ({ notes }) => lay(notes))

  return {
    object,
    ask: () => asked.again(),
    clear() {
      asked.stop()
      crystals = []
      first = true
      geometry.instanceCount = 0
      moved()
    },
    /** @param {boolean} on */
    show(on) {
      shown = on
      object.visible = on
      moved()
    },
    /**
     * @param {number} seconds that go on without movement too
     * @param {number} time that the belt has turned
     * @param {number} ring the outermost orbit
     * @returns {boolean} whether the next picture is wanted at once
     */
    frame(seconds, time, ring) {
      clock = seconds
      if (!shown || !crystals.length) return false
      uniforms.time.value = time
      uniforms.ring.value = ring
      const { unit, deep } = V.seen(spot.set(0, 0, 0))
      uniforms.unit.value = unit * Math.abs(deep)
      let flares = false
      crystals.forEach(({ glow, flares: at }, i) => {
        const left = still.matches ? 0 : Math.max(0, 1 - (seconds - at) / FLARE)
        if (left) flares = true
        light.setX(i, glow + 1.6 * left * left)
      })
      light.needsUpdate = true
      return flares
    },
    close() {
      off.abort()
      asked.stop()
      geometry.dispose()
      object.material.dispose()
    },
  }
}
