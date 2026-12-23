// The planets from far: a small light each, with its share as a ring, all in one draw.

import { BufferAttribute, BufferGeometry, Points, ShaderMaterial } from '../../three/three.js'
import { within } from '../../map/camera.js'
import { FULL, GONE } from '../look.js'
import { MIXED } from './square.js'

/** @import { Far } from '../look.js' */

const MOST = 256
/** The least radius of a light, px; its ring is wider. */
const LEAST = 3
const RING = 9

/** @returns {Far} */
export function far() {
  const geometry = new BufferGeometry()
  const places = new BufferAttribute(new Float32Array(MOST * 3), 3)
  /** Radius, ring, share, and how strong: below 0 for one that nobody is on. */
  const how = new BufferAttribute(new Float32Array(MOST * 4), 4)
  geometry.setAttribute('position', places)
  geometry.setAttribute('how', how)
  const uniforms = { dots: { value: 1 } }
  const material = new ShaderMaterial({
    ...MIXED,
    uniforms,
    vertexShader: `
attribute vec4 how;
uniform float dots;
varying vec4 h;
varying float wide;
void main() {
  h = how;
  wide = max(how.y + 2., how.x * 2.5);
  gl_Position = projectionMatrix * viewMatrix * vec4(position, 1.);
  gl_PointSize = 2. * wide * dots;
}`,
    fragmentShader: `
varying vec4 h;
varying float wide;
void main() {
  vec2 at = (gl_PointCoord - .5) * 2. * wide;
  at.y = -at.y;
  float r = length(at), turn = atan(at.x, at.y) / 6.2831853, much = abs(h.w), awake = step(0., h.w);
  if (turn < 0.) turn += 1.;
  float disc = smoothstep(h.x + .6, h.x - .6, r), line = smoothstep(1.3, .4, abs(r - h.y));
  vec3 light = mix(vec3(.45, .52, .60), vec3(1., .95, .88), awake);
  vec4 c = vec4(light * (disc + .30 * exp(-r / h.x * 1.4) * smoothstep(wide, wide * .6, r)), disc);
  vec3 tone = mix(vec3(.40, .52, .58), vec3(.55, .88, .96), awake) * (turn <= h.z ? 1. : .22);
  gl_FragColor = mix(c, vec4(tone, 1.), line * (turn <= h.z ? 1. : .5)) * much;
}`,
  })
  const object = new Points(geometry, material)
  object.frustumCulled = false
  object.renderOrder = 3
  object.onBeforeRender = (renderer) => {
    uniforms.dots.value = renderer.getPixelRatio()
  }
  return {
    object,
    frame(lights) {
      const drawn = lights.filter(({ px }) => px < GONE).slice(0, MOST)
      drawn.forEach(({ at, px, share, awake }, i) => {
        places.setXYZ(i, at.x, at.y, at.z)
        const much = within((GONE - px) / (GONE - FULL), 0, 1)
        how.setXYZW(i, Math.max(LEAST, px), Math.max(RING, px * 1.24), share, awake ? much : -much)
      })
      geometry.setDrawRange(0, drawn.length)
      places.needsUpdate = true
      how.needsUpdate = true
    },
    close() {
      geometry.dispose()
      material.dispose()
    },
  }
}
