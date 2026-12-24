// The trails of the members: a soft ribbon behind each, all of them one draw. What was flown round a planet moves on with it,
// and what one leaves as it comes to rest fades where it is.

import { BufferAttribute, BufferGeometry, DoubleSide, DynamicDrawUsage, Mesh, ShaderMaterial, Vector2 } from '../three/three.js'

/** @import { PerspectiveCamera } from 'three' */
/** @import { Flier, Spot } from './members.js' */

/** @typedef {{ at: Spot, far: number }} Round a body now, and the radius of the ring round it */
/**
 * @typedef {{ at: Spot, off: Spot, place: string | null, held: number, laid: number, gap: boolean }} Kept off: from its place, in
 *   the radius of its ring; laid: the second it was there; gap: nothing is seen between it and the next
 */

/** How many places of a trail are kept, and the seconds between two. */
const KEPT = 60
const EVERY = 0.2
/** So many seconds a place of a trail is seen. */
export const LASTS = KEPT * EVERY
const ROWS = KEPT + 1
/** So many members have a trail. */
const MOST = 64

const VERTEX = `
uniform vec2 screen;
uniform float zoom;
attribute vec3 along;
attribute vec3 tint;
attribute float left;
attribute float side;
varying vec3 vTint;
varying float vLeft;
varying float vSide;
void main() {
  vec4 here = projectionMatrix * viewMatrix * vec4(position, 1.0);
  vec4 next = projectionMatrix * viewMatrix * vec4(position + along, 1.0);
  vec2 way = (next.xy / next.w - here.xy / here.w) * screen;
  way = length(way) > 1e-5 ? normalize(way) : vec2(1.0, 0.0);
  float px = clamp(zoom * 0.5 / here.w, 1.8, 7.0) * (0.35 + 0.65 * left);
  here.xy += vec2(-way.y, way.x) * side * px * 2.0 / screen * here.w;
  vTint = tint;
  vLeft = left;
  vSide = side;
  gl_Position = here;
}`

const FRAGMENT = `
varying vec3 vTint;
varying float vLeft;
varying float vSide;
void main() {
  gl_FragColor = vec4(vTint, min(1.0, (1.0 - vSide * vSide) * 1.5) * vLeft * sqrt(vLeft));
}`

export function trails() {
  const corners = MOST * ROWS * 2
  const geometry = new BufferGeometry()
  /** @param {string} name @param {number} size */
  const numbers = (name, size) => {
    const all = new BufferAttribute(new Float32Array(corners * size), size).setUsage(DynamicDrawUsage)
    geometry.setAttribute(name, all)
    return all
  }
  const [position, along, tint, left, side] = [numbers('position', 3), numbers('along', 3), numbers('tint', 3), numbers('left', 1), numbers('side', 1)]
  const index = []
  for (let i = 0; i < corners / 2; i++) {
    side.setX(i * 2, -1)
    side.setX(i * 2 + 1, 1)
    if (i % ROWS < KEPT) index.push(i * 2, i * 2 + 1, i * 2 + 2, i * 2 + 1, i * 2 + 3, i * 2 + 2)
  }
  geometry.setIndex(index)
  const uniforms = { screen: { value: new Vector2(1, 1) }, zoom: { value: 1 } }
  const material = new ShaderMaterial({ uniforms, vertexShader: VERTEX, fragmentShader: FRAGMENT, transparent: true, depthWrite: false, side: DoubleSide })
  const object = new Mesh(geometry, material)
  object.frustumCulled = false
  /** By name, the newest first. @type {Map<string, Kept[]>} */
  const all = new Map()
  /** Who rests now. */
  const resting = new Set()
  let since = 0
  let last = 0

  /** @param {Flier} flier @param {(place: string | null) => Round | undefined} round @param {number} laid @returns {Kept} */
  function kept({ at, place, held }, round, laid) {
    const its = round(place)
    const off = its ? { x: (at.x - its.at.x) / its.far, y: (at.y - its.at.y) / its.far, z: (at.z - its.at.z) / its.far } : at
    return { at: { x: at.x, y: at.y, z: at.z }, off, place, held: its ? held : 0, laid, gap: false }
  }
  /** Where a kept place is now. @param {Kept} one @param {(place: string | null) => Round | undefined} round @returns {Spot} */
  function now({ at, off, place, held }, round) {
    const its = held ? round(place) : undefined
    if (!its) return at
    /** @param {'x' | 'y' | 'z'} w */
    const mixed = (w) => at[w] + (its.at[w] + off[w] * its.far - at[w]) * held
    return { x: mixed('x'), y: mixed('y'), z: mixed('z') }
  }

  return {
    object,
    /**
     * @param {(Flier & { colour: string, rests: boolean })[]} fliers colour: `#rrggbb`; rests: it lays no more of its trail
     * @param {(place: string | null) => Round | undefined} round
     * @param {PerspectiveCamera} eye @param {number} height of the screen, px @param {number} seconds
     */
    frame(fliers, round, eye, height, seconds) {
      since += Math.max(0, seconds - last)
      last = seconds
      const keeps = since >= EVERY
      since %= EVERY
      const names = new Set(fliers.map(({ name }) => name))
      for (const name of all.keys()) {
        if (names.has(name)) continue
        all.delete(name)
        resting.delete(name)
      }
      uniforms.screen.value.set(height * eye.aspect, height)
      uniforms.zoom.value = (height / 2) * eye.projectionMatrix.elements[5]
      for (const flier of fliers) {
        const row = all.get(flier.name) ?? []
        all.set(flier.name, row)
        const first = row[0]
        if (flier.rests) resting.add(flier.name)
        else if (keeps || resting.has(flier.name)) {
          const next = kept(flier, round, seconds)
          // The way it went at rest is not drawn.
          if (resting.delete(flier.name) && first) row.unshift({ ...next, gap: true }, { ...first, gap: true })
          row.unshift(next)
        }
        while (row.length > KEPT || (row.length && seconds - row[row.length - 1].laid > LASTS)) row.pop()
      }
      const shown = fliers.filter(({ name, rests }) => !rests || all.get(name)?.length).slice(0, MOST)
      shown.forEach((flier, n) => {
        const row = all.get(flier.name) ?? []
        // The ribbon of one that rests ends where it was laid last.
        const head = flier.rests ? [] : [{ at: flier.at, share: 1 }]
        const spots = [...head, ...row.map((one) => ({ at: now(one, round), share: one.gap ? 0 : 1 - (seconds - one.laid) / LASTS }))]
        const end = spots.length - 1
        const [r, g, b] = [1, 3, 5].map((from) => parseInt(flier.colour.slice(from, from + 2), 16) / 255)
        for (let i = 0; i < ROWS; i++) {
          const { at, share } = spots[Math.min(i, end)]
          const [newer, older] = [spots[Math.min(Math.max(0, i - 1), end)].at, spots[Math.min(i + 1, end)].at]
          for (const k of [(n * ROWS + i) * 2, (n * ROWS + i) * 2 + 1]) {
            position.setXYZ(k, at.x, at.y, at.z)
            along.setXYZ(k, newer.x - older.x, newer.y - older.y, newer.z - older.z)
            tint.setXYZ(k, r, g, b)
            left.setX(k, share)
          }
        }
      })
      geometry.setDrawRange(0, shown.length * KEPT * 6)
      for (const numbers of [position, along, tint, left]) numbers.needsUpdate = true
    },
    close() {
      geometry.dispose()
      material.dispose()
    },
  }
}
