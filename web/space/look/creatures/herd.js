// Many creatures at once: each kind is built twice, in full for one near by and lighter for the rest, and each of the
// two is one draw for all of that kind.

import { turnTo, within } from '../../../map/camera.js'
import {
  BufferAttribute,
  BufferGeometry,
  DoubleSide,
  DynamicDrawUsage,
  Group,
  InstancedBufferAttribute,
  InstancedBufferGeometry,
  InstancedMesh,
  Matrix4,
  Points,
  Quaternion,
  ShaderMaterial,
  Vector2,
  Vector3,
} from '../../../three/three.js'
import { MIXED } from '../square.js'
import { Body } from './body.js'
import { BODY, HALO, HALO_LIGHT, SIGN, SIGN_LIGHT, SKIN, SPARK, SPARK_LIGHT } from './shaders.js'

/** @import { Box3, PerspectiveCamera } from 'three' */

/**
 * @typedef {object} Kind
 * @property {string} kind
 * @property {(body: Body) => void} build
 * @property {number} size half its length, beside the others
 * @property {number} fine the detail of the full body
 * @property {number} tempo beats beside a common one
 * @property {number} [stir] how much it moves about on its place
 * @property {number} wild how much it breathes, lashes and starts
 * @property {number} grown how far its points are pushed aside
 * @property {number} earth from a dark shell, 0, to one of bark and bone, 1
 * @property {number[][]} [colours] the two tones of its shell and what shines on its edges, each as r, g, b up to 1
 * @property {'CLEAR_WINGS' | 'PUPIL'} [skin] what its skin has that no other has
 * @property {number[][]} [sign] from far, up to five lights `[x, y, radius]`; a radius under 0 is a ring
 */
/**
 * @typedef {object} Creature
 * @property {string} name
 * @property {string} kind
 * @property {{ x: number, y: number, z: number }} at
 * @property {{ x: number, y: number, z: number }} to the way it looks
 * @property {keyof typeof STATES} state
 * @property {number} size half the length of a creature of size 1
 * @property {number} [swell] how many times that it is drawn, however far it is
 */
/**
 * @typedef {object} Shape
 * @property {InstancedMesh<InstancedBufferGeometry, ShaderMaterial>} mesh
 * @property {InstancedBufferAttribute} live
 * @property {InstancedBufferAttribute} self
 * @property {number[][]} halos
 * @property {{ middle: Vector3, half: Vector3 }} box the space its body takes, at rest
 */
/** @typedef {{ kind: Kind, full: Shape, light: Shape }} Built */
/**
 * @typedef {object} Pose what a creature does now, on its way to what its state asks
 * @property {number} beats a second
 * @property {number} fold
 * @property {number} haste
 * @property {number} glow
 * @property {number} ask
 * @property {number} beat
 * @property {Vector3} to
 * @property {number} bank
 * @property {number} start
 * @property {number} push
 * @property {boolean} off it sets out, and does not come in
 * @property {boolean} near it is drawn in full
 */

/** What each state asks of a body. */
const STATES = {
  work: { beats: 2.3, fold: 0, haste: 0, glow: 1, ask: 0 },
  wait: { beats: 0.42, fold: 0.06, haste: 0, glow: 0.5, ask: 0 },
  rest: { beats: 0.1, fold: 1, haste: 0, glow: 0.13, ask: 0 },
  way: { beats: 3, fold: 0, haste: 1, glow: 1, ask: 0 },
  ask: { beats: 1.25, fold: 0, haste: 0, glow: 0.85, ask: 1 },
}
const SHELL = [
  [0.021, 0.008, 0.034],
  [0.034, 0.016, 0.009],
  [0.5, 0.26, 0.72],
]
/** More beats a second would flicker at 30 pictures. */
const MOST_BEATS = 4
/**
 * After so much a beat begins again. Its numbers stay fine enough for the graphics card however long the page is open,
 * and each wave in `BODY` and `SKIN` ends a whole round there.
 */
export const LAP = 5000 * Math.PI * 2
/** The share of detail of a light body. */
const LIGHT = 0.28
/** Half a body's length on the screen from which it is drawn in full, px; no more than the largest `MOST_NEAR` are. */
const NEAR = 50
const MOST_NEAR = 4
/** The least half length of a body with a sign, px; none grows to more than `MOST_GROWN` times its size for that. */
const LEAST = 32
const MOST_GROWN = 2.6
const SIGN_LIGHTS = 5
/** Lamps of a creature, on the average. */
const HALOS = 12

const at = new Vector3()
const way = new Vector3()
const side = new Vector3()
const up = new Vector3()
const scale = new Vector3()
const spot = new Vector3()
const down = new Vector3()
const turn = new Quaternion()
const roll = new Quaternion()
const place = new Matrix4()
const screen = new Vector2()
const AHEAD = new Vector3(1, 0, 0)

/** @param {Kind[]} kinds @param {number} most */
export function herd(kinds, most) {
  const object = new Group()
  const tall = { value: 1 }
  const lamps = most * HALOS
  /** @type {Map<string, Built>} */
  const built = new Map()
  /** @type {Map<string, Pose>} */
  const poses = new Map()
  const signed = kinds.filter(({ sign }) => sign)

  const lights = new BufferGeometry()
  const spark = new BufferAttribute(new Float32Array(most * 4), 4)
  const own = new BufferAttribute(new Float32Array(most * 2), 2)
  const which = new BufferAttribute(new Float32Array(most), 1)
  lights.setAttribute('position', new BufferAttribute(new Float32Array(most * 3), 3))
  lights.setAttribute('spark', spark)
  lights.setAttribute('own', own)
  lights.setAttribute('which', which)
  const glows = new BufferGeometry()
  const glow = new BufferAttribute(new Float32Array(lamps * 4), 4)
  const shine = new BufferAttribute(new Float32Array(lamps), 1)
  glows.setAttribute('position', new BufferAttribute(new Float32Array(lamps * 3), 3))
  glows.setAttribute('glow', glow)
  glows.setAttribute('shine', shine)
  const dots = signed.flatMap(({ sign = [] }) =>
    Array.from({ length: SIGN_LIGHTS }, (_, i) => new Vector3(...(sign[i] ?? [0, 0, 0]))),
  )
  const sparks = points(lights, SPARK, SPARK_LIGHT, { tall }, 4)
  const halos = points(glows, HALO, HALO_LIGHT, { tall }, 6)
  const signs = points(lights, SIGN, SIGN_LIGHT, { tall, dots: { value: dots } }, 7)
  signs.material.defines = { COUNT: Math.max(1, dots.length) }
  signs.material.depthTest = false
  signs.visible = dots.length > 0
  object.add(sparks, halos, signs)

  /** @param {Kind} kind @param {number} fine @returns {Shape} */
  function shape(kind, fine) {
    const body = new Body(fine, kind.grown)
    kind.build(body)
    const geometry = new InstancedBufferGeometry()
    for (const [name, numbers] of Object.entries(body.list))
      geometry.setAttribute(name, new BufferAttribute(new Float32Array(numbers), numbers.length / body.points))
    // Wings come last, so what stands behind a membrane shows through it.
    geometry.setIndex([...body.faces.flesh, ...body.faces.lamps, ...body.faces.wings])
    const four = () => new InstancedBufferAttribute(new Float32Array(most * 4), 4).setUsage(DynamicDrawUsage)
    const [live, self] = [four(), four()]
    geometry.setAttribute('live', live)
    geometry.setAttribute('self', self)
    const [dusk, bark, edge] = (kind.colours ?? SHELL).map(([r, g, b]) => new Vector3(r, g, b))
    const material = new ShaderMaterial({
      ...MIXED,
      depthWrite: true,
      side: DoubleSide,
      defines: kind.skin ? { [kind.skin]: 1 } : {},
      uniforms: {
        tall,
        earth: { value: kind.earth },
        dusk: { value: dusk },
        bark: { value: bark },
        shine: { value: edge },
      },
      vertexShader: BODY,
      fragmentShader: SKIN,
    })
    const mesh = new InstancedMesh(geometry, material, most)
    mesh.frustumCulled = false
    mesh.renderOrder = 5
    mesh.count = 0
    mesh.instanceMatrix.setUsage(DynamicDrawUsage)
    object.add(mesh)
    geometry.computeBoundingBox()
    const { min, max } = /** @type {Box3} */ (geometry.boundingBox)
    const box = { middle: min.clone().add(max).divideScalar(2), half: max.clone().sub(min).divideScalar(2) }
    return { mesh, live, self, halos: body.halos, box }
  }

  /** Moves a pose on by `dt` seconds. @param {Pose} pose @param {Creature} one @param {Kind} kind @param {number} dt */
  function move(pose, { state, to }, kind, dt) {
    const goal = STATES[state]
    const soft = dt > 0 ? 1 - Math.exp(-dt * 3.2) : 1
    for (const key of /** @type {(keyof typeof goal)[]} */ (Object.keys(goal)))
      pose[key] += (goal[key] - pose[key]) * soft
    pose.off = goal.haste > 0
    pose.beat += dt * Math.min(MOST_BEATS, pose.beats * kind.tempo) * Math.PI * 2
    way.set(to.x, to.y, to.z)
    if (way.lengthSq() > 0) {
      way.normalize()
      const bend = pose.to.x * way.z - pose.to.z * way.x
      // It turns round the height, never over its head, where the body would tip from one side to the other.
      const from = Math.atan2(pose.to.z, pose.to.x)
      const turned = from + turnTo(from, Math.atan2(way.z, way.x)) * soft * 0.9
      const high = within(pose.to.y + (way.y - pose.to.y) * soft * 0.9, -0.95, 0.95)
      const flat = Math.sqrt(1 - high * high)
      pose.to.set(Math.cos(turned) * flat, high, Math.sin(turned) * flat)
      pose.bank += (Math.max(-0.7, Math.min(0.7, bend * 1.6)) - pose.bank) * soft
    }
    pose.push *= Math.exp(-dt * 6)
    pose.start += (pose.push - pose.start) * (1 - Math.exp(-dt * 14))
    if (Math.random() < dt * 0.35 * kind.wild * (1 - 0.8 * pose.fold))
      pose.push = kind.wild * (Math.random() < 0.5 ? -1.6 : 1.6)
  }

  return {
    object,
    /** Builds the next kind; whether there are more. */
    build() {
      const kind = kinds[built.size]
      if (kind) built.set(kind.kind, { kind, full: shape(kind, kind.fine), light: shape(kind, LIGHT) })
      return built.size < kinds.length
    },
    /**
     * @param {Creature[]} creatures
     * @param {PerspectiveCamera} eye
     * @param {number} height of the screen, px
     * @param {number} dt seconds since the last picture; at 0 each is at once as its state asks
     * @returns {number[]} how far below its place each reaches on the screen
     */
    frame(creatures, eye, height, dt) {
      const zoom = (height / 2) * eye.projectionMatrix.elements[5]
      const here = new Set()
      for (const { full, light } of built.values()) full.mesh.count = light.mesh.count = 0
      let n = 0
      let lit = 0
      /** @type {number[]} */
      const low = []
      const sizes = creatures.map(({ name, at: { x, y, z }, kind, size }) => {
        const half = size * (built.get(kind)?.kind.size ?? 0)
        const px = (half * zoom) / Math.max(0.001, at.set(x, y, z).distanceTo(eye.position))
        // One that is near stays so for a while, or it would flicker between its two bodies.
        return { name, px, rank: px * (poses.get(name)?.near ? 1.2 : 1) }
      })
      const near = new Set(
        sizes
          .filter(({ rank }) => rank > NEAR * 1.1)
          .sort((a, b) => b.rank - a.rank)
          .slice(0, MOST_NEAR)
          .map(({ name }) => name),
      )
      for (const [k, one] of creatures.slice(0, most).entries()) {
        const its = built.get(one.kind)
        if (!its) {
          low.push(0)
          continue
        }
        const { kind } = its
        const mark = marked(one.name)
        here.add(one.name)
        const { x, y, z } = one.to
        const pose = poses.get(one.name) ?? {
          ...STATES[one.state],
          beat: mark * 40,
          to: new Vector3(x, y, z).normalize(),
          bank: 0,
          start: 0,
          push: 0,
          off: false,
          near: false,
        }
        poses.set(one.name, pose)
        move(pose, one, kind, dt)

        at.set(one.at.x, one.at.y, one.at.z)
        const real = one.size * kind.size
        const half = (one.swell ?? 1) * (kind.sign ? real * Math.max(1, Math.min(MOST_GROWN, LEAST / sizes[k].px)) : real)
        const drift = (kind.stir ?? 1) * (1 - pose.haste) * (1 - 0.8 * pose.fold)
        const t = ((kind.stir ?? 1) * pose.beat) / (Math.PI * 2 * kind.tempo)
        at.x += Math.sin(t * 0.47) * 0.05 * half * drift
        at.y += Math.sin(t * 1.1) * 0.1 * half * drift
        side.crossVectors(pose.to, up.set(0, 1, 0)).normalize()
        up.crossVectors(side, pose.to)
        turn.setFromRotationMatrix(place.makeBasis(pose.to, up, side)).multiply(roll.setFromAxisAngle(AHEAD, pose.bank))
        place.compose(at, turn, scale.setScalar(half))

        pose.near = near.has(one.name)
        const body = pose.near ? its.full : its.light
        const { middle, half: wide } = its.full.box
        down.setFromMatrixColumn(eye.matrixWorld, 1).negate().applyQuaternion(turn.conjugate())
        low.push(half * (down.dot(middle) + down.multiply(wide).length()))
        const i = body.mesh.count++
        body.mesh.setMatrixAt(i, place)
        body.live.setXYZW(i, pose.beat % LAP, pose.fold, pose.off ? pose.haste : -pose.haste, pose.glow)
        body.self.setXYZW(i, mark, pose.ask, pose.start, kind.wild)
        for (const [lx, ly, lz, r] of body.halos) {
          if (lit === lamps) break
          bend(spot.set(lx, ly, lz), pose, kind.wild).applyMatrix4(place)
          glow.setXYZW(lit, spot.x, spot.y, spot.z, r * half)
          shine.setX(lit++, pose.glow)
        }
        spark.setXYZW(n, at.x, at.y, at.z, half)
        which.setX(n, signed.indexOf(kind))
        own.setXY(n++, pose.glow, mark)
      }
      lights.setDrawRange(0, n)
      glows.setDrawRange(0, lit)
      for (const numbers of [spark, own, which, glow, shine]) numbers.needsUpdate = true
      for (const { full, light } of built.values())
        for (const { mesh, live, self } of [full, light]) {
          mesh.visible = mesh.count > 0
          if (mesh.visible) mesh.instanceMatrix.needsUpdate = live.needsUpdate = self.needsUpdate = true
        }
      for (const name of poses.keys()) if (!here.has(name)) poses.delete(name)
      return low
    },
    close() {
      for (const { full, light } of built.values())
        for (const { mesh } of [full, light]) {
          mesh.geometry.dispose()
          mesh.material.dispose()
          mesh.dispose()
        }
      lights.dispose()
      glows.dispose()
      for (const { material } of [sparks, halos, signs]) material.dispose()
    },
  }

  /**
   * Lights drawn as points, all in one draw.
   * @param {BufferGeometry} geometry
   * @param {string} vertexShader
   * @param {string} fragmentShader
   * @param {Record<string, { value: any }>} uniforms
   * @param {number} order
   */
  function points(geometry, vertexShader, fragmentShader, uniforms, order) {
    const all = new Points(geometry, new ShaderMaterial({ ...MIXED, uniforms, vertexShader, fragmentShader }))
    all.frustumCulled = false
    all.renderOrder = order
    all.onBeforeRender = (renderer) => {
      tall.value = renderer.getDrawingBufferSize(screen).y / 2
    }
    return all
  }
}

/** A number from 0 to 1 that a name keeps. @param {string} name */
function marked(name) {
  let hash = 2166136261
  for (const letter of name) hash = Math.imul(hash ^ letter.charCodeAt(0), 16777619)
  return ((hash >>> 0) % 997) / 997
}

/**
 * Moves a point as the last lines of `BODY` do, which all points of a body share.
 * @param {Vector3} p
 * @param {Pick<Pose, 'beat' | 'start' | 'fold' | 'haste' | 'ask' | 'off'>} pose
 * @param {number} wild
 */
export function bend(p, { beat, start, fold, haste, ask, off }, wild) {
  p.y += (0.03 * Math.sin(beat * 0.5 - p.x * 1.6) + 0.055 * ask * Math.max(p.x, 0)) * (1 - 0.7 * fold)
  p.x *= 1 + 0.2 * haste
  p.y *= 1 - 0.13 * haste
  p.z *= 1 - 0.1 * haste
  const breath = 1 + 0.03 * wild * Math.sin(beat * 0.35 - p.x * 2)
  p.y *= breath
  p.z *= breath
  const coil = off ? 4 * haste * (1 - haste) * wild : 0
  const q = Math.max(-p.x - 0.15, 0)
  p.z += ((wild * 0.26 * q * q) / (1 + 0.6 * q)) * Math.sin(beat * 0.31 - q * 1.6) * (1 - 0.75 * fold)
  p.y += (coil * 0.03 * p.x * p.x) / (1 + 0.5 * Math.abs(p.x)) + start * 0.05 * p.x
  p.x *= 1 - 0.06 * coil
  return p
}
