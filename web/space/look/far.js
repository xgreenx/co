// The planets from far: a small light each in the colour of its kind, all in one draw.

import { BufferAttribute, BufferGeometry, Points, ShaderMaterial } from '../../three/three.js'
import { within } from '../../map/camera.js'
import { FULL, GONE } from '../look.js'
import { colour, MIXED } from './square.js'

/** @import { Far } from '../look.js' */

const MOST = 1024
/** The least radius of a light, px. */
const LEAST = 3
/** How strong the light of one that steps back is. */
const BACK = 0.4

/** @returns {Far} */
export function far() {
  const geometry = new BufferGeometry()
  const places = new BufferAttribute(new Float32Array(MOST * 3), 3)
  const tones = new BufferAttribute(new Float32Array(MOST * 3), 3)
  const sizes = new BufferAttribute(new Float32Array(MOST), 1)
  geometry.setAttribute('position', places)
  geometry.setAttribute('tone', tones)
  geometry.setAttribute('size', sizes)
  const uniforms = { dots: { value: 1 } }
  const material = new ShaderMaterial({
    ...MIXED,
    uniforms,
    vertexShader: `
attribute vec3 tone;
attribute float size;
uniform float dots;
varying vec3 c;
varying float r;
void main() {
  c = tone;
  r = size;
  gl_Position = projectionMatrix * viewMatrix * vec4(position, 1.);
  gl_PointSize = 5. * r * dots;
}`,
    fragmentShader: `
varying vec3 c;
varying float r;
void main() {
  float off = length(gl_PointCoord - .5) * 5. * r, disc = 1. - smoothstep(r - .6, r + .6, off);
  gl_FragColor = vec4(c * (disc + .30 * exp(-off / r * 1.4) * (1. - smoothstep(1.5 * r, 2.5 * r, off))), disc * max(c.r, max(c.g, c.b)));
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
      const drawn = lights.filter(({ px, alone }) => alone || px < GONE).slice(0, MOST)
      drawn.forEach(({ at, px, tone, awake, least = LEAST, alone = false }, i) => {
        const { x, y, z } = colour(tone).multiplyScalar((alone ? 1 : within((GONE - px) / (GONE - FULL), 0, 1)) * (awake ? 1 : BACK))
        places.setXYZ(i, at.x, at.y, at.z)
        tones.setXYZ(i, x, y, z)
        sizes.setX(i, Math.max(least, px))
      })
      geometry.setDrawRange(0, drawn.length)
      for (const one of [places, tones, sizes]) one.needsUpdate = true
    },
    close() {
      geometry.dispose()
      material.dispose()
    },
  }
}
