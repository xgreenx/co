// The share of a task as a ring of light round its planet: it starts at the top and goes with the clock.

import { Mesh, ShaderMaterial } from '../three/three.js'
import { colour, facing, MIXED, square } from './look/square.js'

const DRAWN = `
varying vec2 v;
uniform float share, awake, show;
uniform vec3 tone;
void main() {
  float m = length(v), px = fwidth(m), off = m - 1.24, turn = atan(v.x, v.y) / 6.2831853;
  if (abs(off) > .2) discard;
  if (turn < 0.) turn += 1.;
  float past = turn <= share ? 0. : min(turn - share, 1. - turn) * 7.8, away = length(vec2(off, past)), has = step(.0001, share);
  float line = smoothstep(.013 + px, .013 - px, away) * has, rail = smoothstep(.004 + px, .004 - px, abs(off));
  vec4 c = vec4(tone * .26 * exp(-away * 22.) * awake * has, 0.);
  c = mix(c, vec4(tone * .3, .4), rail * .7);
  gl_FragColor = mix(c, vec4(mix(tone, vec3(1.), .15) * mix(.6, 1., awake), 1.), line) * show;
}`

/** @param {number} radius of the planet */
export function ring(radius) {
  const uniforms = { share: { value: 0 }, awake: { value: 1 }, show: { value: 0 }, tone: { value: colour('#7fdcf0') } }
  const material = new ShaderMaterial({ ...MIXED, uniforms, vertexShader: facing(1.46), fragmentShader: DRAWN })
  const mesh = new Mesh(square, material)
  mesh.frustumCulled = false
  mesh.renderOrder = 2
  mesh.scale.setScalar(radius)
  return {
    mesh,
    /** @param {number} share @param {boolean} awake */
    set(share, awake) {
      uniforms.share.value = share
      uniforms.awake.value = awake ? 1 : 0
    },
    /** @param {number} show 0 to 1 */
    show(show) {
      uniforms.show.value = show
      mesh.visible = show > 0
    },
    close: () => material.dispose(),
  }
}
