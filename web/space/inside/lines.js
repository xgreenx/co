// The rings of the parts round a star, as thin lines.

import { DoubleSide, Mesh, PlaneGeometry, ShaderMaterial } from '../../three/three.js'
import { colour, MIXED } from '../look/square.js'

/** @import { Vector3 as Point } from 'three' */

const MOST = 24

export function lines() {
  const radii = new Float32Array(MOST)
  const uniforms = { radii: { value: radii }, seen: { value: 0 }, tone: { value: colour('#7fb4cc') } }
  const object = new Mesh(
    new PlaneGeometry(2, 2).rotateX(-Math.PI / 2),
    new ShaderMaterial({
      ...MIXED,
      side: DoubleSide,
      depthTest: false,
      uniforms,
      vertexShader: 'varying vec2 at; void main() { vec4 world = modelMatrix * vec4(position, 1.); at = (world.xyz - modelMatrix[3].xyz).xz; gl_Position = projectionMatrix * viewMatrix * world; }',
      fragmentShader: `
varying vec2 at;
uniform float radii[${MOST}], seen;
uniform vec3 tone;
void main() {
  float r = length(at), px = max(fwidth(r), 1e-5), near = 0.;
  for (int i = 0; i < ${MOST}; i++) if (radii[i] > 0.) near += 1. - smoothstep(px * .2, px * 1.3, abs(r - radii[i]));
  if (near == 0.) discard;
  gl_FragColor = vec4(tone * near * .2 * seen, 0.);
}`,
    }),
  )
  object.renderOrder = -2
  object.frustumCulled = false
  object.visible = false
  return {
    object,
    /** @param {number[]} all the distances of the rings from the star */
    lie(all) {
      radii.fill(0)
      radii.set(all.slice(0, MOST))
      object.scale.setScalar(Math.max(...all, 1) * 1.02)
    },
    /** @param {Point} at the star @param {number} seen 0 to 1 */
    frame(at, seen) {
      object.position.copy(at)
      uniforms.seen.value = seen * seen
      object.visible = seen > 0 && radii[0] > 0
    },
    close() {
      object.geometry.dispose()
      object.material.dispose()
    },
  }
}
