// Fine stars behind the planets and a few among them: most are one dot, few are larger with a soft edge.

import { AdditiveBlending, BufferAttribute, BufferGeometry, Points, ShaderMaterial } from '../../three/three.js'
import { numbers } from '../numbers.js'

const BEHIND = 9000
const AMONG = 260
/** So many of those behind have a glow. */
const LARGE = 26

/** @param {{ time: { value: number } }} of */
export function stars({ time }) {
  const number = numbers(4242)
  const all = BEHIND + AMONG
  const at = new Float32Array(all * 3)
  const light = new Float32Array(all * 4)
  for (let i = 0; i < all; i++) {
    const among = i >= BEHIND
    const turn = number() * 2 * Math.PI
    if (among) {
      const far = 1100 * Math.sqrt(number())
      at.set([far * Math.cos(turn), (number() - 0.5) * 700, far * Math.sin(turn)], i * 3)
    } else {
      const y = 2 * number() - 1
      const out = Math.sqrt(1 - y * y)
      const far = 5000 + 7000 * number()
      at.set([far * out * Math.cos(turn), far * y, far * out * Math.sin(turn)], i * 3)
    }
    // Few bright ones, many faint: each step brighter is about three times as rare.
    const bright = i < LARGE ? 1.7 + 1.1 * number() : 0.13 + 0.75 * number() ** 7
    light.set([...(number() < 0.16 ? [1, 0.8, 0.62] : [0.74, 0.86, 1]), among ? bright * 0.55 : bright], i * 4)
  }
  const geometry = new BufferGeometry()
  geometry.setAttribute('position', new BufferAttribute(at, 3))
  geometry.setAttribute('light', new BufferAttribute(light, 4))
  const material = new ShaderMaterial({
    transparent: true,
    depthWrite: false,
    blending: AdditiveBlending,
    uniforms: { time, dots: { value: 1 } },
    vertexShader: `
attribute vec4 light;
varying vec3 colour;
varying float glow;
uniform float dots, time;
void main() {
  gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.);
  float b = light.a, size = (b > 1. ? 13. * b : 1. + 2.6 * b * b) * dots;
  // A faint star keeps its light by covering one dot less brightly, else it flickers as the view moves.
  float shown = max(size, 1.6 * dots);
  colour = light.rgb * b * (size * size) / (shown * shown) * 1.7 * (1. + .12 * sin(time * (.6 + b * 2.) + position.x));
  gl_PointSize = shown * 1.5;
  glow = step(1., b);
}`,
    fragmentShader: `
varying vec3 colour;
varying float glow;
void main() {
  float r = length(gl_PointCoord - .5) * 2.;
  float dot_ = exp(-r * r * 3.2) * (1. - smoothstep(.7, 1., r)), large = exp(-r * r * 260.) * 1.6 + exp(-r * 8.5) * .20 * (1. - smoothstep(.5, 1., r));
  gl_FragColor = vec4(colour * mix(dot_, large, glow), 1.);
  #include <colorspace_fragment>
}`,
  })
  const object = new Points(geometry, material)
  object.frustumCulled = false
  object.renderOrder = -10
  object.onBeforeRender = (renderer) => {
    material.uniforms.dots.value = renderer.getPixelRatio()
  }
  return {
    object,
    close() {
      geometry.dispose()
      material.dispose()
    },
  }
}
