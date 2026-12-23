// A quiet sky: fine stars, and a sun of plain light that breathes.

import { AdditiveBlending, BufferAttribute, BufferGeometry, Mesh, Points, ShaderMaterial } from '../../three/three.js'
import { numbers } from '../numbers.js'
import { facing, MIXED, square } from './square.js'

/** @import { Sky } from '../look.js' */

const STARS = 1400

/** @param {{ radius: number }} of @returns {Sky} */
export function sky({ radius }) {
  const uniforms = { time: { value: 0 }, dots: { value: 1 } }
  const light = new ShaderMaterial({
    ...MIXED,
    uniforms,
    vertexShader: facing(3.2),
    fragmentShader: `
varying vec2 v;
uniform float time;
void main() {
  float r = length(v), px = fwidth(r), disc = smoothstep(1. + px, 1. - px, r), breath = 1. + .06 * sin(time * .5);
  vec3 ball = mix(vec3(1., .97, .90), vec3(1., .84, .66), smoothstep(.35, 1., r));
  float air = exp(-max(r - 1., 0.) * 3.4) * .55 * breath * smoothstep(3.2, 2., r);
  gl_FragColor = vec4(ball * disc + vec3(1., .80, .58) * air * (1. - disc), disc);
}`,
  })
  const sun = new Mesh(square, light)
  sun.frustumCulled = false
  sun.scale.setScalar(radius)

  const number = numbers(23)
  const geometry = new BufferGeometry()
  const places = Float32Array.from({ length: STARS * 3 }, () => 0)
  for (let i = 0; i < STARS; i++) {
    const y = 2 * number() - 1
    const angle = 2 * Math.PI * number()
    const out = Math.sqrt(1 - y * y)
    places.set([out * Math.cos(angle), y, out * Math.sin(angle)], 3 * i)
  }
  geometry.setAttribute('position', new BufferAttribute(places, 3))
  geometry.setAttribute('bright', new BufferAttribute(Float32Array.from({ length: STARS }, () => number() ** 4), 1))
  const shine = new ShaderMaterial({
    transparent: true,
    depthTest: false,
    depthWrite: false,
    blending: AdditiveBlending,
    uniforms,
    // The stars turn with the view and never come nearer.
    vertexShader: `
attribute float bright;
uniform float dots;
varying float b;
void main() {
  b = .22 + .78 * bright;
  gl_Position = projectionMatrix * vec4(mat3(viewMatrix) * position * 1000., 1.);
  gl_Position.z = 0.;
  gl_PointSize = dots * (1.2 + 1.6 * bright);
}`,
    fragmentShader: `
varying float b;
void main() {
  gl_FragColor = vec4(vec3(.80, .87, 1.) * b * smoothstep(1., .3, length(gl_PointCoord - .5) * 2.), 1.);
}`,
  })
  const behind = new Points(geometry, shine)
  behind.frustumCulled = false
  behind.renderOrder = -10
  behind.onBeforeRender = (renderer) => {
    uniforms.dots.value = renderer.getPixelRatio()
  }
  return {
    sun,
    behind,
    time(seconds) {
      uniforms.time.value = seconds
    },
    close() {
      geometry.dispose()
      light.dispose()
      shine.dispose()
    },
  }
}
