// The orbits as thin lines, and fine dust round the viewer at every depth, by which he sees that he moves.

import { BufferAttribute, BufferGeometry, DoubleSide, Group, Mesh, PlaneGeometry, Points, ShaderMaterial, Vector3, Vector4 } from '../three/three.js'
import { numbers } from './numbers.js'
import { colour, MIXED } from './look/square.js'

const MANY = 260

/** The same cloud in two sizes, one fading in as the other goes, so that no zoom empties the space. @param {0 | 1} size */
const cloud = (size) => `
uniform vec3 middle;
uniform float far, dots;
varying float a;
void main() {
  float two = log2(far), step = floor(two), part = two - step, wide = exp2(step + ${size}.) * 2.4;
  vec3 box = vec3(wide, wide * .5, wide), from = (fract(position - middle / box + .5) - .5) * box;
  vec4 at = viewMatrix * vec4(middle + from, 1.);
  gl_Position = projectionMatrix * at;
  a = ${size ? 'part' : '1. - part'};
  a *= (1. - smoothstep(.6, 1., max(abs(from.x), abs(from.z)) / wide * 2.)) * smoothstep(.1, .35, -at.z / far) * (.25 + .75 * position.x);
  gl_PointSize = dots * (1.3 + 1.1 * position.y);
}`

const SPECK = `
varying float a;
void main() {
  gl_FragColor = vec4(vec3(.62, .74, .86) * a * .42 * (1. - smoothstep(.2, 1., length(gl_PointCoord - .5) * 2.)), 0.);
}`

const LINES = `
varying vec2 at;
uniform vec4 rings;
uniform vec3 tone, hole;
uniform float seen;
void main() {
  float r = length(at), px = max(fwidth(r), 1e-4);
  vec4 near = 1. - smoothstep(vec4(px * .2), vec4(px * 1.3), abs(vec4(r) - rings));
  gl_FragColor = vec4(tone * (near.x + near.y + near.z + near.w * .5) * .3 * seen * smoothstep(hole.z * .97, hole.z + .001, distance(at, hole.xy)), 0.);
}`

export function ground() {
  const uniforms = { middle: { value: new Vector3() }, far: { value: 1 }, dots: { value: 1 } }
  const specks = new BufferGeometry()
  specks.setAttribute('position', new BufferAttribute(Float32Array.from({ length: MANY * 3 }, numbers(11)), 3))
  const dust = /** @type {const} */ ([0, 1]).map((size) => {
    const points = new Points(specks, new ShaderMaterial({ ...MIXED, uniforms, vertexShader: cloud(size), fragmentShader: SPECK }))
    points.renderOrder = -3
    return points
  })
  const rings = { value: new Vector4() }
  const hole = { value: new Vector3() }
  const seen = { value: 1 }
  const orbits = new Mesh(
    new PlaneGeometry(2, 2).rotateX(-Math.PI / 2),
    new ShaderMaterial({
      ...MIXED,
      side: DoubleSide,
      depthTest: false,
      uniforms: { rings, hole, seen, tone: { value: colour('#7fb4cc') } },
      vertexShader: `varying vec2 at; void main() { vec4 world = modelMatrix * vec4(position, 1.); at = world.xz; gl_Position = projectionMatrix * viewMatrix * world; }`,
      fragmentShader: LINES,
    }),
  )
  orbits.renderOrder = -2
  const group = new Group()
  group.add(...dust, orbits)
  for (const one of group.children) one.frustumCulled = false
  return {
    group,
    /** @param {number[]} radii of the four orbits */
    orbits(radii) {
      rings.value.fromArray(radii)
      orbits.scale.setScalar(Math.max(...radii) * 1.02)
    },
    /** @param {number} much how well the orbits are seen, 0 to 1 */
    fade(much) {
      seen.value = much
      orbits.visible = much > 0
    },
    /**
     * @param {{ x: number, y: number, z: number, far: number }} at
     * @param {number} dots of the screen in a px
     * @param {{ x: number, z: number, wide: number } | undefined} ring of the planet he is near: the orbit's line ends there
     */
    frame({ x, y, z, far }, dots, ring) {
      hole.value.set(ring?.x ?? 0, ring?.z ?? 0, ring?.wide ?? 0)
      uniforms.middle.value.set(x, y, z)
      uniforms.far.value = far
      uniforms.dots.value = dots
    },
    close() {
      specks.dispose()
      orbits.geometry.dispose()
      for (const one of [...dust, orbits]) one.material.dispose()
    },
  }
}
