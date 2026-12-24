// What stands far behind: galaxies and other suns with their planets. Each is a flat disc in space, so it shifts and tilts
// as the viewer moves.

import {
  AdditiveBlending, BufferAttribute, DoubleSide, InstancedBufferAttribute, InstancedBufferGeometry, Mesh, ShaderMaterial, Vector3,
} from '../../three/three.js'
import { numbers } from '../numbers.js'

/** @import { Texture } from 'three' */

const EACH = 8
const HUES = [[0.55, 0.75, 1.2], [1.15, 0.55, 0.95], [0.45, 1.05, 0.95], [1.2, 0.8, 0.45], [0.8, 0.6, 1.25]]
/** How high above or below the orbits they stand, by turns. */
const RISES = [-0.46, -0.8, -0.36, 0.3]

const SPIRAL = `
vec3 spiral(float r, float a, float round_) {
  float slow = time * .006 * l.z, s = sin(slow), k = cos(slow);
  vec2 lies = mat2(k, -s, s, k) * q;
  vec4 n = texture2D(tile, lies * .23 + l.y * 7.), f = texture2D(tile, lies.yx * .71 + l.y * 3.);
  float wind = 2. * (a - time * .006) + 5.2 * log(r + .06) + l.y * 6.28 + (n.r - .5) * 1.6;
  float arm = .5 + .5 * cos(wind), lane = .5 + .5 * cos(wind + 1.1);
  float disc = exp(-r * 3.1) * (.16 + 1.25 * arm * arm * (.35 + 1.1 * n.r)) * (1. - .6 * lane * lane * f.r);
  // Its middle is a ball, so it looks the same from each side.
  vec3 warm = vec3(1.1, .86, .62);
  return mix(warm, h, smoothstep(.04, .42, r)) * disc * .62 + warm * (exp(-round_ * round_ * 110.) * .9 + exp(-round_ * 13.) * .36)
    + vec3(.95, .42, .95) * smoothstep(.62, .95, f.r) * arm * exp(-r * 3.6) * .5;
}`

const SYSTEM = `
vec3 system(float r, float round_) {
  float w = max(fwidth(r), .002);
  vec3 c = mix(h, vec3(1.), .25) * (exp(-round_ * round_ * 700.) * 2.4 + exp(-round_ * 15.) * .8 + exp(-round_ * 6.) * .06);
  for (int i = 0; i < 5; i++) {
    float far = .24 + .155 * float(i), turn = l.y * 40. + float(i) * 2.3 + time * .05 / pow(far * 4., 1.5);
    vec2 d = q - far * vec2(cos(turn), sin(turn));
    c += h * .042 * (1. - smoothstep(0., 1.5 * w, abs(r - far))) + mix(vec3(1.), h.zxy, .55) * .75 * exp(-dot(d, d) * (3200. - 500. * float(i)));
  }
  return c;
}`

/** @param {{ time: { value: number }, tile: Texture }} of tile: the clouds' picture, for the clumps in the arms */
export function beyond({ time, tile }) {
  const number = numbers(771)
  /** @type {Record<'at' | 'one' | 'two' | 'look' | 'hue', number[]>} */
  const each = { at: [], one: [], two: [], look: [], hue: [] }
  for (let i = 0; i < EACH * 2; i++) {
    const system = i % 2
    const spot = i >> 1
    const round = ((spot + system * 0.5 + (number() - 0.5) * 0.3) / EACH) * 2 * Math.PI
    const rise = RISES[(spot + system * 2) % RISES.length] + (number() - 0.5) * 0.14
    const far = 7400 + 1800 * number()
    const wide = system ? 330 + 170 * number() : 650 + 750 * number()
    const z = new Vector3(Math.cos(round) * Math.cos(rise), Math.sin(rise), Math.sin(round) * Math.cos(rise))
    const x = new Vector3(0, 1, 0).cross(z).normalize()
    const y = new Vector3().crossVectors(z, x)
    // Tilted away from the viewer by 35 to 70 degrees, any way round.
    const way = number() * 2 * Math.PI
    const lean = 0.6 + 0.6 * number()
    const one = x.clone().multiplyScalar(Math.cos(way)).addScaledVector(y, Math.sin(way))
    const two = y.clone().multiplyScalar(Math.cos(way)).addScaledVector(x, -Math.sin(way))
    two.multiplyScalar(Math.cos(lean)).addScaledVector(z, Math.sin(lean))
    each.at.push(...z.multiplyScalar(far).toArray())
    each.one.push(...one.multiplyScalar(wide).toArray())
    each.two.push(...two.multiplyScalar(wide).toArray())
    each.look.push(system, number(), number() < 0.5 ? -1 : 1, 0.75 + 0.5 * number())
    each.hue.push(...HUES[Math.floor(number() * HUES.length)])
  }
  const geometry = new InstancedBufferGeometry()
  geometry.instanceCount = EACH * 2
  geometry.setAttribute('position', new BufferAttribute(new Float32Array([-1, -1, 0, 1, -1, 0, -1, 1, 0, 1, 1, 0]), 3))
  geometry.setIndex([0, 1, 2, 2, 1, 3])
  for (const [name, list] of Object.entries(each))
    geometry.setAttribute(name, new InstancedBufferAttribute(new Float32Array(list), list.length / (EACH * 2)))
  const material = new ShaderMaterial({
    transparent: true,
    depthTest: false,
    depthWrite: false,
    side: DoubleSide,
    blending: AdditiveBlending,
    uniforms: { time, tile: { value: tile } },
    vertexShader: `
attribute vec3 at, one, two, hue;
attribute vec4 look;
varying vec2 q, seen;
varying vec4 l;
varying vec3 h;
void main() {
  q = position.xy;
  l = look;
  h = hue;
  vec4 mid = viewMatrix * vec4(at, 1.), p = viewMatrix * vec4(at + one * q.x + two * q.y, 1.);
  seen = (p.xy / -p.z - mid.xy / -mid.z) * -mid.z / length(one);
  gl_Position = projectionMatrix * p;
}`,
    fragmentShader: `
uniform float time;
uniform sampler2D tile;
varying vec2 q, seen;
varying vec4 l;
varying vec3 h;
${SPIRAL}
${SYSTEM}
void main() {
  float r = length(q), round_ = length(seen);
  vec3 c = l.x < .5 ? spiral(r, atan(q.y, q.x) * l.z, round_) : system(r, round_);
  gl_FragColor = vec4(c * (1. - smoothstep(.62, 1., r)) * l.w, 1.);
  #include <colorspace_fragment>
}`,
  })
  const object = new Mesh(geometry, material)
  object.frustumCulled = false
  object.renderOrder = -15
  return {
    object,
    close() {
      geometry.dispose()
      material.dispose()
    },
  }
}
