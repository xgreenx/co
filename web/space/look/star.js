// The star of a big task: a small sun in the colour of its kind, on one plate that faces the viewer.

import { Group, Mesh, ShaderMaterial } from '../../three/three.js'
import { COLOURS, kind as kindOf } from '../../planets.js'
import { NOISE } from './grounds.js'
import { colour, facing, MIXED, square } from './square.js'

/** @import { Planet } from '../look.js' */

/** How far its glow reaches, in radii. */
const GLOW = 3
const RADIUS = 34

/** @param {{ id: string, seed: number }} of @returns {Planet} */
export function star({ id, seed }) {
  const { bright } = COLOURS[kindOf(id)]
  const uniforms = { time: { value: 0 }, awake: { value: 1 }, own: { value: seed % 61 }, tone: { value: colour(bright) } }
  const material = new ShaderMaterial({
    ...MIXED,
    uniforms,
    vertexShader: facing(GLOW),
    fragmentShader: `
varying vec2 v;
uniform float time, awake, own;
uniform vec3 tone;
${NOISE}
void main() {
  float r = length(v), px = max(fwidth(r), 1e-4), disc = 1. - smoothstep(1. - px, 1. + px * .4, r);
  vec3 c = vec3(0.);
  if (disc > 0.) {
    float up = sqrt(max(0., 1. - r * r));
    vec3 p = vec3(v, up) * 2.6 + own;
    float fire = layers(p + vec3(0., time * .05, time * .03) + layers(p * 1.7 - time * .04, 2) * .9, 3);
    c = mix(tone * tone * .5, tone, smoothstep(.3, .7, fire)) * (.55 + .75 * up) * (.8 + fire) + vec3(.35) * smoothstep(.6, .8, fire) * disc;
  }
  float out_ = max(r - 1., 0.), ray = .82 + .18 * noise(vec3(normalize(v + 1e-5) * 3.4 + own, time * .12));
  c += tone * (.62 * exp(-out_ * 5.5) + .2 * exp(-out_ * 1.7) * ray) * (1. - disc) * (1. - smoothstep(1.9, ${GLOW.toFixed(1)}, r));
  gl_FragColor = vec4((1. - exp(-c * 1.35)) * mix(.4, 1., awake), disc);
  #include <colorspace_fragment>
}`,
  })
  const plate = new Mesh(square, material)
  plate.frustumCulled = false
  const group = new Group().add(plate)
  group.scale.setScalar(RADIUS)
  return {
    group,
    radius: RADIUS,
    reach: 1.3,
    tone: bright,
    part() {},
    grow(radius) {
      group.scale.setScalar(radius)
    },
    wake(now) {
      uniforms.awake.value = now ? 1 : 0
    },
    move({ time }) {
      uniforms.time.value = time
    },
    close() {
      material.dispose()
    },
  }
}
