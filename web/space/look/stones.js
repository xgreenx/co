// A ring of small stones round the sun with dust between them: two draws.

import {
  AdditiveBlending, BufferAttribute, BufferGeometry, Group, InstancedBufferAttribute, InstancedBufferGeometry, Mesh, Points,
  ShaderMaterial, SphereGeometry, Vector3,
} from '../../three/three.js'
import { numbers } from '../numbers.js'
import { NOISE } from './grounds.js'
import { tint } from './tint.js'

const STONES = 620
export const DUST = 2600
/** Half the ring's breadth and height. */
const BROAD = 62
const HIGH = 16

/** Where a stone is: `place` holds its turn, its distance from the ring's middle, its height and its size. */
const ROUND = `
attribute vec4 place;
uniform float time, ring;
vec3 round_() {
  float far = ring + place.y, turn = place.x + time * .014 * pow(ring / far, 1.5);
  return vec3(cos(turn) * far, place.z, sin(turn) * far);
}`

/** A ball of few sides, each corner pulled in or out. @param {() => number} number */
function stone(number) {
  const shape = new SphereGeometry(1, 7, 5)
  const at = shape.getAttribute('position')
  /** Corners that lie together move together. @type {Map<string, number>} */
  const pulled = new Map()
  for (let i = 0; i < at.count; i++) {
    const corner = [at.getX(i), at.getY(i), at.getZ(i)]
    const key = corner.map((one) => Math.round(one * 1e3) + 0).join()
    const far = pulled.get(key) ?? 0.62 + 0.55 * number()
    pulled.set(key, far)
    at.setXYZ(i, corner[0] * far, corner[1] * far * 0.8, corner[2] * far)
  }
  return shape
}

/** @param {{ time: { value: number } }} of */
export function stones({ time }) {
  const number = numbers(9021)
  /** Mostly in the middle, seldom at the edge: -1 to 1. */
  const bell = () => (number() + number() + number()) / 1.5 - 1
  const place = () => [number() * 2 * Math.PI, BROAD * bell(), HIGH * bell()]
  const ring = { value: 0 }
  const sun = tint.light

  const one = stone(number)
  const many = new InstancedBufferGeometry()
  many.setAttribute('position', one.getAttribute('position'))
  many.setIndex(one.getIndex())
  many.instanceCount = STONES
  const places = Array.from({ length: STONES }, () => [...place(), 0.8 + 5.4 * number() ** 5])
  const spins = places.flatMap(() => {
    const { x, y, z } = new Vector3(number() - 0.5, number() - 0.5, number() - 0.5).normalize()
    return [x, y, z, (number() - 0.5) * 0.9]
  })
  const tones = places.flatMap(() => {
    const [grey, warm] = [0.55 + 0.6 * number(), number()]
    return [grey * (1 + 0.16 * warm), grey, grey * (1.12 - 0.2 * warm)]
  })
  many.setAttribute('place', new InstancedBufferAttribute(new Float32Array(places.flat()), 4))
  many.setAttribute('spin', new InstancedBufferAttribute(new Float32Array(spins), 4))
  many.setAttribute('tone', new InstancedBufferAttribute(new Float32Array(tones), 3))
  const rocks = new Mesh(
    many,
    new ShaderMaterial({
      uniforms: { time, ring, sun },
      vertexShader: `
${ROUND}
attribute vec4 spin;
attribute vec3 tone;
varying vec3 own, w, shade;
varying float seed;
varying mat3 turned;
vec3 about(vec3 v, vec3 a, float r) { return v * cos(r) + cross(a, v) * sin(r) + a * dot(a, v) * (1. - cos(r)); }
void main() {
  float r = spin.w * time + place.x * 40.;
  own = position;
  seed = place.x * 57.;
  shade = tone;
  turned = mat3(about(vec3(1., 0., 0.), spin.xyz, r), about(vec3(0., 1., 0.), spin.xyz, r), about(vec3(0., 0., 1.), spin.xyz, r));
  vec3 mid = round_();
  // One right before the eye would show its few corners, and hide what is behind.
  w = mid + turned * position * min(place.w, distance(cameraPosition, mid) * .035);
  gl_Position = projectionMatrix * viewMatrix * vec4(w, 1.);
}`,
      fragmentShader: `
${NOISE}
uniform vec3 sun;
varying vec3 own, w, shade;
varying float seed;
varying mat3 turned;
float rough(vec3 p) { return noise(p * 3.) * .8 + noise(p * 8.) * .4 + noise(p * 19.) * .22 + noise(p * 43.) * .12; }
void main() {
  vec3 side = normalize(cross(dFdx(w), dFdy(w)));
  if (dot(side, cameraPosition - w) < 0.) side = -side;
  // Far away no grain shows, and only the broad waves are reckoned.
  float near = clamp(.03 / max(length(fwidth(own)), 1e-4), 0., 1.);
  near *= smoothstep(.1, .3, near);
  vec3 p = own + seed, n = normalize(mix(side, turned * normalize(own), .55));
  float h = noise(p * 3.) * .8 + .37;
  if (near > .02) {
    float e = .012;
    h = rough(p);
    vec3 slope = vec3(rough(p + vec3(e, 0., 0.)), rough(p + vec3(0., e, 0.)), rough(p + vec3(0., 0., e))) - h;
    n = normalize(n - turned * slope / e * .16 * near);
  }
  vec3 rock = mix(vec3(.07, .065, .07), vec3(.36, .33, .31), smoothstep(.55, 1.25, h)) * (.75 + .5 * noise(p * 1.7));
  // From far a dark side would be a black dot before a bright cloud, so the sky lights it.
  vec3 lit = mix(vec3(.26, .3, .4), vec3(.014, .016, .024), smoothstep(0., .3, near)) + mix(sun, vec3(1.), .45) * max(dot(n, normalize(-w)), 0.);
  gl_FragColor = vec4(rock * lit * shade * mix(2.6, 1.5, near), 1.);
  #include <colorspace_fragment>
}`,
    }),
  )

  const grains = Array.from({ length: DUST }, () => [...place(), 0.25 + 0.75 * number() ** 2])
  const fine = new BufferGeometry()
  fine.setAttribute('position', new BufferAttribute(new Float32Array(DUST * 3), 3))
  fine.setAttribute('place', new BufferAttribute(new Float32Array(grains.flat()), 4))
  const dots = { value: 1 }
  const dust = new Points(
    fine,
    new ShaderMaterial({
      transparent: true,
      depthWrite: false,
      blending: AdditiveBlending,
      uniforms: { time, ring, sun, dots },
      vertexShader: `
${ROUND}
uniform float dots;
uniform vec3 sun;
varying vec3 light;
void main() {
  gl_Position = projectionMatrix * viewMatrix * vec4(round_(), 1.);
  float size = 2600. / gl_Position.w;
  gl_PointSize = clamp(size, 1.3, 3.) * dots;
  light = mix(sun, vec3(1., .93, .86), .5) * place.w * .62 * min(1., size / 1.3);
}`,
      fragmentShader: `
varying vec3 light;
void main() {
  gl_FragColor = vec4(light * (1. - smoothstep(.2, 1., length(gl_PointCoord - .5) * 2.)), 1.);
  #include <colorspace_fragment>
}`,
    }),
  )
  dust.renderOrder = -5
  dust.onBeforeRender = (renderer) => {
    dots.value = renderer.getPixelRatio()
  }
  const object = new Group().add(rocks, dust)
  for (const part of [rocks, dust]) part.frustumCulled = false
  return {
    object,
    /** @param {number} far the distance of the ring's middle from the sun */
    lie(far) {
      ring.value = far
    },
    close() {
      one.dispose()
      for (const part of [rocks, dust]) {
        part.geometry.dispose()
        part.material.dispose()
      }
    },
  }
}
