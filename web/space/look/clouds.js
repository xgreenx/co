// Clouds behind the whole view: painted once into a tile that joins itself on all sides, then laid out at three depths.

import {
  BufferAttribute,
  BufferGeometry,
  Camera,
  GLSL3,
  LinearFilter,
  LinearMipmapLinearFilter,
  Matrix4,
  Mesh,
  RepeatWrapping,
  Scene,
  ShaderMaterial,
  Vector2,
  Vector3,
  WebGLRenderTarget,
} from '../../three/three.js'
import { CHANCE } from './chance.js'
import { rested } from './chip.js'

/** @import { WebGLRenderer } from 'three' */
/** @import { SkyColours } from './colours.js' */

/** The tile is painted in this many strips, so that no single draw holds the browser up. */
const STRIPS = 16

const PAINT = `precision highp float;
precision highp int;
in vec2 spot;
out vec4 o;
${CHANCE}
float chance(ivec2 i, int n, int s) {
  i = ((i % n) + n) % n;
  return share(stir(uint(i.x) * 3216391831u + stir(uint(i.y) * 3420839631u + stir(uint(s) * 4158938657u + 3u))));
}
/** Smooth noise that starts anew after n cells. */
float soft(vec2 p, int n, int s) {
  ivec2 i = ivec2(floor(p));
  vec2 f = fract(p);
  f = f * f * f * (f * (f * 6. - 15.) + 10.);
  return mix(mix(chance(i, n, s), chance(i + ivec2(1, 0), n, s), f.x), mix(chance(i + ivec2(0, 1), n, s), chance(i + 1, n, s), f.x), f.y);
}
float many(vec2 p, int n, int s, int steps, float keep) {
  float v = 0., a = 1., all = 0.;
  for (int k = 0; k < steps; k++) { v += a * soft(p * float(n), n, s + k); all += a; n *= 2; a *= keep; }
  return v / all;
}
/** Thin bright folds, as where two sheets of gas meet. */
float folds(vec2 p, int n, int s, int steps) {
  float v = 0., a = 1., all = 0., on = 1.;
  for (int k = 0; k < steps; k++) {
    float r = 1. - abs(2. * soft(p * float(n), n, s + k) - 1.);
    r *= r;
    v += a * r * on;
    all += a;
    on = clamp(r * 1.6, 0., 1.);
    n *= 2;
    a *= .55;
  }
  return v / all;
}
vec2 bent(vec2 p, int n, int s, float by) { return p + by * (vec2(many(p, n, s, 5, .5), many(p, n, s + 40, 5, .5)) - .5); }
float gas(vec2 p) {
  vec2 q = bent(bent(p, 3, 11, .20), 13, 23, .022);
  float mass = smoothstep(.36, .84, many(q, 3, 101, 6, .56)), body = many(q, 7, 131, 9, .66), wisp = folds(bent(p, 7, 61, .10), 5, 171, 8);
  // The rim frays: the thinner the gas, the more of it the fine noise eats away; the inside keeps its threads.
  float left = clamp(mass * 1.7 - (1. - mass) * (1.15 - body * .9 - wisp * .75), 0., 1.);
  return 1. - exp(-left * (.10 + 1.5 * smoothstep(.28, .80, body * .62 + wisp * .50)) * 1.35);
}
void main() {
  float g = gas(spot), e = .0045;
  // Lit from one side: brighter where the gas thins out towards the light.
  float lit = clamp(.5 + 5.5 * (g - gas(spot + vec2(e, e * 1.6))) + 2.4 * (g - gas(spot + 4. * vec2(e, e * 1.6))), 0., 1.);
  float thread = folds(bent(spot, 5, 211, .22), 5, 231, 6), hue = smoothstep(.30, .70, many(bent(spot, 2, 311, .3), 3, 331, 4, .5));
  o = vec4(sqrt(g), lit, thread, hue);
}`

const LAY = `precision highp float;
precision highp int;
in vec2 at;
out vec4 o;
uniform sampler2D tile;
uniform mat4 back;
uniform vec3 eye, tones[6];
uniform vec2 second;
uniform float time, sun;
${CHANCE}
// The sky is laid out twice, each time from the pole across, so that no cloud is squeezed: once for what lies below the
// horizon and once for what lies above; between them one passes into the other.
vec2 low, high, lowX, lowY, highX, highY;
float up;
vec4 layer(float s, mat2 m, vec2 by) {
  vec4 c = vec4(0.);
  if (up < 1.) c += (1. - up) * textureGrad(tile, m * low * s + by, m * lowX * s, m * lowY * s);
  if (up > 0.) c += up * textureGrad(tile, m * high * s + by, m * highX * s, m * highY * s);
  return c;
}
void main() {
  vec4 far = back * vec4(at, 1., 1.);
  vec3 d = normalize(far.xyz / far.w - eye);
  low = d.xz / (1. - min(d.y, .7));
  high = d.zx / (1. + max(d.y, -.7)) + vec2(.31, .64);
  lowX = dFdx(low); lowY = dFdy(low); highX = dFdx(high); highY = dFdy(high);
  up = smoothstep(.02, .42, d.y);

  const mat2 as = mat2(1., 0., 0., 1.), turned = mat2(0., -1., 1., 0.);
  // The nearer a layer, the more it moves with him.
  vec2 go = eye.xz * 1e-5;
  vec4 wide = layer(.31, as, go * 1.5 + vec2(.13, .81));
  vec4 a = layer(.55, as, go * 2. + time * vec2(.00010, .00004));
  vec4 b = layer(.83, turned, go * 5. + vec2(.37, .12) + time * vec2(-.00016, .00007));
  vec4 c = layer(2.3, as, go * 9. + vec2(.71, .55));

  float open = smoothstep(.42, .90, wide.a * .75 + .35 * wide.r), fine = .35 + 1.1 * c.b + .35 * c.r;
  float deep = a.r * a.r * mix(.25, 1., open), near = b.r * b.r * open * (.45 + .95 * c.r + .5 * c.b);
  float shade = mix(.16, 1.55, a.g), light = mix(.12, 1.7, b.g), dust = smoothstep(.35, .85, b.r) * (1. - b.g) * (.5 + c.r);
  vec3 body = mix(mix(tones[2], tones[4], a.a * .85), tones[5], smoothstep(.52, .80, wide.a) * second.x);
  vec3 front = mix(mix(tones[2], tones[4], (1. - b.a) * .7), tones[5] * 1.15, smoothstep(.50, .82, 1. - a.a) * second.y);

  vec3 colour = tones[0] + tones[1] * (a.a * .5 + .18) * (.12 + a.b * .30) * (.25 + open) + body * deep * shade * fine * .62;
  colour *= max(1. - .72 * dust, 0.);
  colour += front * near * light * fine * .95 + tones[3] * near * near * light * light * (.26 + 1.1 * b.b * c.b) + tones[3] * deep * deep * a.b * shade * .22;
  // Quieter behind the sun, so that its rim stands against the dark.
  float away = acos(clamp(dot(d, -normalize(eye)), -1., 1.)) * length(eye) / sun;
  colour *= mix(.22, 1., smoothstep(1., 4.6, away)) * .82;
  colour /= 1. + colour * .55;
  o = vec4(mix(1.055 * pow(colour, vec3(1. / 2.4)) - .055, colour * 12.92, vec3(lessThanEqual(colour, vec3(.0031308)))) + grain(gl_FragCoord.xy), 1.);
}`

/** One triangle over the whole picture. */
const whole = () =>
  new BufferGeometry().setAttribute('position', new BufferAttribute(new Float32Array([-1, -1, 0, 3, -1, 0, -1, 3, 0]), 3))

/** @param {{ sun: number, time: { value: number }, colours: SkyColours }} of sun: its radius */
export function clouds({ sun, time, colours }) {
  const tile = new WebGLRenderTarget(1, 1, {
    depthBuffer: false,
    wrapS: RepeatWrapping,
    wrapT: RepeatWrapping,
    magFilter: LinearFilter,
    minFilter: LinearMipmapLinearFilter,
  })
  const geometry = whole()
  const material = new ShaderMaterial({
    glslVersion: GLSL3,
    depthTest: false,
    depthWrite: false,
    uniforms: {
      tile: { value: tile.texture },
      back: { value: new Matrix4() },
      eye: { value: new Vector3() },
      tones: { value: colours.tones.map((tone) => new Vector3(...tone)) },
      second: { value: new Vector2(...colours.second) },
      time,
      sun: { value: sun },
    },
    vertexShader: 'out vec2 at; void main() { at = position.xy; gl_Position = vec4(at, 1., 1.); }',
    fragmentShader: LAY,
  })
  const object = new Mesh(geometry, material)
  object.frustumCulled = false
  object.renderOrder = -20
  object.onBeforeRender = (_, __, camera) => {
    material.uniforms.back.value.multiplyMatrices(camera.matrixWorld, camera.projectionMatrixInverse)
    material.uniforms.eye.value.setFromMatrixPosition(camera.matrixWorld)
  }
  let closed = false
  return {
    object,
    /** @param {WebGLRenderer} renderer @param {number} side of the tile, px */
    async paint(renderer, side) {
      tile.setSize(side, side)
      const paint = new ShaderMaterial({
        glslVersion: GLSL3,
        depthTest: false,
        depthWrite: false,
        vertexShader: 'out vec2 spot; void main() { spot = position.xy * .5 + .5; gl_Position = vec4(position.xy, 0., 1.); }',
        fragmentShader: PAINT,
      })
      const wall = new Mesh(geometry, paint)
      wall.frustumCulled = false
      const scene = new Scene().add(wall)
      const eye = new Camera()
      tile.scissorTest = true
      for (let i = 0; i < STRIPS && !closed; i++) {
        tile.scissor.set(0, (side / STRIPS) * i, side, side / STRIPS)
        // The smaller sizes come from the whole tile, so with the last strip.
        tile.texture.generateMipmaps = i === STRIPS - 1
        renderer.setRenderTarget(tile)
        renderer.render(scene, eye)
        renderer.setRenderTarget(null)
        await rested(renderer)
      }
      paint.dispose()
    },
    close() {
      closed = true
      tile.dispose()
      geometry.dispose()
      material.dispose()
    },
  }
}
