// The members as small bright darts, all in one draw: the nose looks where its member does, and its light says how it
// stands. From far each is a dot, faint until it flies.

import { BufferAttribute, BufferGeometry, Points, ShaderMaterial } from '../../three/three.js'
import { MEMBER } from '../look.js'
import { MIXED } from './square.js'

/** @import { Flock } from '../look.js' */

const MOST = 256
/** The least half length of a dart on the screen, px. */
const LEAST = 1.5
/** Each state's number in the shader. */
const STATES = { rest: 0, wait: 1, work: 2, way: 3, ask: 4 }

/** @returns {Flock} */
export function darts() {
  const geometry = new BufferGeometry()
  const places = new BufferAttribute(new Float32Array(MOST * 3), 3)
  /** The way it looks, and its state. */
  const looks = new BufferAttribute(new Float32Array(MOST * 4), 4)
  geometry.setAttribute('position', places)
  geometry.setAttribute('looks', looks)
  const uniforms = { dots: { value: 1 }, high: { value: 1 }, time: { value: 0 } }
  const material = new ShaderMaterial({
    ...MIXED,
    uniforms,
    vertexShader: `
attribute vec4 looks;
uniform float dots, high, time;
varying vec2 way;
varying float px, wide, state, beat, near;
void main() {
  vec4 at = viewMatrix * vec4(position, 1.);
  vec3 ahead = mat3(viewMatrix) * normalize(looks.xyz + vec3(1e-6, 0., 0.));
  way = length(ahead.xy) > .05 ? normalize(ahead.xy) : vec2(1., 0.);
  gl_Position = projectionMatrix * at;
  px = ${MEMBER.toFixed(2)} * projectionMatrix[1][1] * high * .5 / gl_Position.w;
  near = smoothstep(3., 9., px);
  px = max(${LEAST.toFixed(1)}, px);
  state = looks.w;
  beat = sin(time * (state > 1.5 ? 7. : 2.) + position.x + position.z);
  wide = px * 2.2 + 1.;
  gl_PointSize = 2. * wide * dots;
}`,
    fragmentShader: `
varying vec2 way;
varying float px, wide, state, beat, near;
void main() {
  vec2 on = (gl_PointCoord - .5) * 2. * wide / px;
  on.y = -on.y;
  vec2 at = vec2(dot(on, way), on.x * way.y - on.y * way.x);
  float soft = 1.2 / px, far = length(on), side = abs(at.y);
  float along = clamp(at.x * .5 + .5, 0., 1.);
  float body = smoothstep(soft, -soft, side - .30 * sin(3.1416 * pow(along, 1.7))) * step(abs(at.x), 1.);
  float wing = smoothstep(soft, -soft, abs(at.x + .15 + side * .9) - .16) * smoothstep(soft, -soft, side - .72 - .16 * beat);
  float works = step(1.5, state), asks = step(3.5, state), flies = step(2.5, state) - asks;
  vec3 light = mix(vec3(.45, .52, .60), vec3(.78, .74, .62), step(.5, state));
  light = mix(light, vec3(1., .95, .88), works);
  float cover = max(body, wing * .55);
  vec3 glow = light * (.10 + .16 * works) * exp(-far * 2.2);
  glow += light * flies * .5 * smoothstep(-2., -.6, at.x) * step(at.x, -.4) * exp(-side * 9.);
  glow += light * asks * .5 * smoothstep(.16, 0., abs(far - 1.5 - .4 * beat));
  glow *= smoothstep(2.2, 1.8, far);
  float spot = mix(.4, 1., flies) * smoothstep(1.5, .5, far * px);
  gl_FragColor = mix(vec4(light * spot, spot), vec4(light * cover * (.72 + .28 * along) + glow, cover), near);
}`,
  })
  const object = new Points(geometry, material)
  object.frustumCulled = false
  object.renderOrder = 4
  object.onBeforeRender = (renderer) => {
    uniforms.dots.value = renderer.getPixelRatio()
  }
  return {
    object,
    frame(fliers, _eye, height, seconds) {
      const drawn = fliers.slice(0, MOST)
      drawn.forEach(({ at, to, state }, i) => {
        places.setXYZ(i, at.x, at.y, at.z)
        looks.setXYZW(i, to.x, to.y, to.z, STATES[state])
      })
      geometry.setDrawRange(0, drawn.length)
      places.needsUpdate = true
      looks.needsUpdate = true
      uniforms.high.value = height
      uniforms.time.value = seconds % 3600
    },
    close() {
      geometry.dispose()
      material.dispose()
    },
  }
}
