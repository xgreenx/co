// A sun of fire: fine veins that flow, a white rim that frays, a wide glow, thin arcs that rise and fall back.

import {
  AdditiveBlending,
  BufferAttribute,
  BufferGeometry,
  Camera,
  DoubleSide,
  Group,
  LinearFilter,
  LinearMipmapLinearFilter,
  Mesh,
  PlaneGeometry,
  RepeatWrapping,
  Scene,
  ShaderMaterial,
  SphereGeometry,
  WebGLRenderTarget,
} from '../../three/three.js'
import { CHANCE } from './chance.js'
import { rested } from './chip.js'
import { tint } from './tint.js'

/** @import { WebGLRenderer } from 'three' */

/** How far the glow reaches, in radii. */
const GLOW = 3.6
const ARCS = 6
/** Each arc is so many threads, each of so many pieces. */
const THREADS = 5
const PIECES = 22

/** One picture that repeats at its edges: veins, patches, and the way everything flows. */
const PAINT = `
precision highp float;
precision highp int;
varying vec2 v;
${CHANCE}
vec2 lean(ivec2 c, int every, int salt) {
  ivec2 w = ((c % every) + every) % every;
  float a = share(stir(uint(w.x) + stir(uint(w.y) + stir(uint(salt))))) * 6.2831853;
  return vec2(cos(a), sin(a));
}
float soft(vec2 p, int every, int salt) {
  vec2 f = fract(p), s = f * f * f * (f * (f * 6. - 15.) + 10.);
  ivec2 c = ivec2(floor(p));
  float a = dot(lean(c, every, salt), f), b = dot(lean(c + ivec2(1, 0), every, salt), f - vec2(1., 0.));
  float d = dot(lean(c + ivec2(0, 1), every, salt), f - vec2(0., 1.)), e = dot(lean(c + 1, every, salt), f - 1.);
  return mix(mix(a, b, s.x), mix(d, e, s.x), s.y) * 1.5;
}
float heap(vec2 p, int every, int salt, int steps) {
  float sum = 0., much = .5;
  for (int i = 0; i < steps; i++) { sum += much * soft(p * float(every), every, salt + i); every *= 2; much *= .53; }
  return sum;
}
float vein(vec2 p, int every, int salt) {
  float sum = 0., much = .6, last = 1.;
  for (int i = 0; i < 4; i++) {
    float r = max(1. - abs(soft(p * float(every), every, salt + i)) * 1.9, 0.);
    r *= r * r;
    sum += r * much * last;
    last = clamp(r * 1.6, .15, 1.);
    every *= 2;
    much *= .62;
  }
  return sum;
}
void main() {
  vec2 bend = vec2(heap(v, 5, 11, 4), heap(v, 5, 31, 4)), p = v + bend * .085;
  float e = 1. / 256.;
  vec2 flow = vec2(heap(v + vec2(0., e), 4, 71, 2) - heap(v - vec2(0., e), 4, 71, 2), heap(v - vec2(e, 0.), 4, 71, 2) - heap(v + vec2(e, 0.), 4, 71, 2)) / e * .055;
  gl_FragColor = clamp(vec4(vein(p, 7, 3), heap(p + bend * .05, 9, 51, 5) * .9 + .5, flow * .5 + .5), 0., 1.);
}`

/** Two takes of the picture, each carried along by the flow and faded out before it is pulled too far. */
const READ = `
uniform sampler2D fire;
uniform float time;
vec2 drift(vec2 at) {
  vec2 way = texture2D(fire, at * .5).ba * 2. - 1.;
  float a = fract(time * .045), b = fract(a + .5);
  return mix(texture2D(fire, at - way * (a - .5) * .16).rg, texture2D(fire, at + vec2(.37, .61) - way * (b - .5) * .16).rg, abs(1. - 2. * a));
}`

const BODY = {
  vertexShader: `
varying vec3 at, world;
void main() {
  at = normalize(position);
  vec4 w = modelMatrix * vec4(position, 1.);
  world = w.xyz;
  gl_Position = projectionMatrix * viewMatrix * w;
}`,
  fragmentShader: `
uniform vec3 light;
uniform float radius;
uniform vec3 place;
varying vec3 at, world;
${READ}
vec2 round_(vec3 n, vec3 much, float size) { return drift(n.yz * size) * much.x + drift(n.zx * size + .3) * much.y + drift(n.xy * size + .6) * much.z; }
void main() {
  vec3 n = normalize(at), much = pow(abs(n), vec3(6.));
  much /= much.x + much.y + much.z;
  // From afar the same fire at twice the size, so that it stays veins and never turns to grain.
  float away = smoothstep(5., 9., length(cameraPosition - place) / radius);
  vec2 fine = vec2(0.);
  if (away < 1.) fine += (1. - away) * round_(n, much, 1.05);
  if (away > 0.) fine += away * round_(n, much, .5);
  float edge = 1. - clamp(dot(n, normalize(cameraPosition - world)), 0., 1.);
  float islands = smoothstep(.46, .74, fine.y), dark = 1. - smoothstep(.24, .5, fine.y), veins = smoothstep(.12, .72, fine.x);
  vec3 full = pow(light, vec3(3.)), deep = pow(light, vec3(6.)) * .22;
  vec3 c = mix(deep, mix(full, light, .24) * .60, smoothstep(.2, .62, fine.y));
  c = mix(c, deep * .5, dark * .7);
  vec3 hot = mix(light, vec3(1.), .45);
  c += mix(full, hot, veins) * veins * (.30 + .75 * islands) + hot * islands * .22;
  c = mix(c, c * mix(vec3(1.), full * 1.5, .55) + full * .10, away);
  // The edge burns out to white, unevenly.
  c = mix(c + full * edge * edge * .6, vec3(.98) + light * .1, smoothstep(.50, .93, edge + (fine.x - .3) * .16));
  gl_FragColor = vec4(c, 1.);
  #include <colorspace_fragment>
}`,
}

const AIR = {
  vertexShader: `
uniform float size;
uniform vec3 place;
varying vec3 world;
void main() {
  // A square through the middle that always faces the eye.
  vec3 to = normalize(cameraPosition - place), side = normalize(cross(vec3(0., 1., 0.), to));
  world = (side * position.x + cross(to, side) * position.y) * size;
  gl_Position = projectionMatrix * viewMatrix * vec4(world + place, 1.);
}`,
  fragmentShader: `
uniform vec3 light;
uniform float radius, size;
uniform vec3 place;
varying vec3 world;
${READ}
${CHANCE}
void main() {
  float off = max(length(cross(normalize(world + place - cameraPosition), cameraPosition - place)) / radius - 1., 0.);
  vec3 to = normalize(cameraPosition - place), side = normalize(cross(vec3(0., 1., 0.), to));
  float a = atan(dot(world, cross(to, side)), dot(world, side)) / 6.2831853;
  // Tongues: long ones that lean, and short quick ones between them.
  float lean = texture2D(fire, vec2(a * 2., time * .006)).g - .5;
  float tall = texture2D(fire, vec2(a * 3. + lean * .10 * off, off * .30 - time * .016)).g, quick = texture2D(fire, vec2(a * 9., off * .9 - time * .05)).r;
  float reach = .030 + .075 * smoothstep(.35, .85, tall) + .045 * quick;
  float rim = exp(-off * off / (reach * reach * .55)), lick = exp(-off / (.05 + .15 * smoothstep(.45, .9, tall))) * (.35 + .9 * quick);
  // By the place on the square, not by the ray: close to the sun no ray passes far from it, and the square's edge would show.
  float end = 1. - smoothstep(1., size / radius, length(world) / radius);
  end *= end;
  vec3 full = pow(light, vec3(2.8));
  float wide = (.42 * exp(-off * 2.9) + .085 * exp(-off * 1.15)) * end * (.80 + .40 * tall);
  gl_FragColor = vec4(vec3(1.15) * rim + mix(full, vec3(1.), .30) * lick * .60 * end + full * wide, 1.);
  #include <colorspace_fragment>
  gl_FragColor.rgb += grain(gl_FragCoord.xy);
}`,
}

const ARC = {
  vertexShader: `
attribute vec3 seat; // along the arc, which side of the ribbon, which thread of all
uniform float time, radius;
uniform vec3 place;
varying vec3 how;
varying float seen;
${CHANCE}
float dice(float n) { return share(stir(floatBitsToUint(n))); }
vec3 mid, way, aside;
float wide, high, bow, slip;
vec3 on(float k) { return normalize(mid + way * k * wide * bow + aside * slip * (1. - k * k * .6)) * (.985 + high * pow(max(1. - k * k, 0.), .62)) * radius; }
void main() {
  float arc = floor(seat.z / ${THREADS}.), thread = mod(seat.z, ${THREADS}.);
  // Each arc rises at a place of its own, falls back, and rises again at another.
  float turn = time / (15. + 9. * dice(arc + .3)) + dice(arc + 7.), round_ = floor(turn), life = turn - round_, s = arc * 17. + round_ * 5.;
  float z = dice(s + 1.) * 1.7 - .85, a = (arc + dice(s + 2.) * .8) / ${ARCS}. * 6.2831853, q = sqrt(1. - z * z);
  mid = vec3(q * cos(a), z, q * sin(a));
  way = normalize(cross(mid, vec3(dice(s + 3.), dice(s + 4.), dice(s + 5.)) - .49));
  aside = cross(mid, way);
  float one = dice(s + thread * 3.1), rise = smoothstep(0., .42, life) * (1. - smoothstep(.62, 1., life));
  wide = .13 + .16 * dice(s + 6.);
  high = (.16 + .30 * dice(s + 7.)) * (.30 + .85 * one) * rise;
  bow = .62 + .55 * dice(s + thread * 7.7);
  slip = (dice(s + thread * 5.3) - .5) * .20;
  float x = seat.x * 2. - 1.;
  vec3 p = on(x), along = normalize(on(min(x + .04, 1.)) - on(max(x - .04, -1.))), eye = normalize(cameraPosition - place - p);
  p += normalize(cross(along, eye)) * seat.y * radius * (.010 + .012 * one) * (1. - .8 * x * x);
  seen = (1. - smoothstep(.25, .62, dot(normalize(p), eye))) * rise * (.5 + .5 * dice(s + thread));
  how = vec3(seat.xy, one);
  gl_Position = projectionMatrix * viewMatrix * vec4(p + place, 1.);
}`,
  fragmentShader: `
uniform vec3 light;
varying vec3 how;
varying float seen;
uniform sampler2D fire;
uniform float time;
void main() {
  // A thin bright thread in a soft light, strongest at the top, lost where it meets the fire.
  float y = how.y * how.y, thread = exp(-y * 26.), soft = exp(-y * 4.) * max(1. - y, 0.), top = pow(max(4. * how.x * (1. - how.x), 0.), .8);
  float beads = texture2D(fire, vec2(how.x * .45 - time * .03 + how.z * 1.7, how.z * 3.)).g;
  vec3 c = mix(pow(light, vec3(1.6)), vec3(1.), .35) * thread * .95 + pow(light, vec3(3.)) * soft * .38;
  gl_FragColor = vec4(c * seen * top * (.12 + .95 * smoothstep(.3, .75, beads)), 1.);
  #include <colorspace_fragment>
}`,
}

function ribbons() {
  const seats = []
  const index = []
  for (let thread = 0; thread < ARCS * THREADS; thread++) {
    for (let i = 0; i <= PIECES; i++) {
      const first = seats.length / 3
      if (i < PIECES) index.push(first, first + 1, first + 2, first + 2, first + 1, first + 3)
      seats.push(i / PIECES, -1, thread, i / PIECES, 1, thread)
    }
  }
  const geometry = new BufferGeometry()
  geometry.setAttribute('seat', new BufferAttribute(new Float32Array(seats), 3))
  geometry.setIndex(index)
  return geometry
}

/** @param {{ radius: number, time: { value: number } }} of */
export function sun({ radius, time }) {
  const fire = new WebGLRenderTarget(1, 1, {
    depthBuffer: false,
    generateMipmaps: true,
    minFilter: LinearMipmapLinearFilter,
    magFilter: LinearFilter,
    wrapS: RepeatWrapping,
    wrapT: RepeatWrapping,
    anisotropy: 4,
  })
  const object = new Group()
  const uniforms = {
    /** Where it stands: the drawings below know it, not the group's own matrix. */
    place: { value: object.position },
    fire: { value: fire.texture },
    time,
    light: tint.light,
    radius: { value: radius },
    size: { value: radius * GLOW },
  }
  const bright = /** @type {const} */ ({ transparent: true, depthWrite: false, blending: AdditiveBlending, side: DoubleSide })
  const parts = [
    new Mesh(new SphereGeometry(radius, 48, 24), new ShaderMaterial({ ...BODY, uniforms })),
    new Mesh(new PlaneGeometry(2, 2), new ShaderMaterial({ ...AIR, ...bright, uniforms })),
    new Mesh(ribbons(), new ShaderMaterial({ ...ARC, ...bright, uniforms })),
  ]
  for (const part of parts) part.frustumCulled = false
  return {
    object: object.add(...parts),
    /** @param {WebGLRenderer} renderer @param {number} side of the painted picture, px */
    async paint(renderer, side) {
      fire.setSize(side, side)
      const paint = new ShaderMaterial({
        vertexShader: 'varying vec2 v; void main() { v = uv; gl_Position = vec4(position.xy, 0., 1.); }',
        fragmentShader: PAINT,
        depthTest: false,
        depthWrite: false,
      })
      const wall = new Mesh(new PlaneGeometry(2, 2), paint)
      wall.frustumCulled = false
      renderer.setRenderTarget(fire)
      renderer.render(new Scene().add(wall), new Camera())
      renderer.setRenderTarget(null)
      await rested(renderer)
      wall.geometry.dispose()
      paint.dispose()
    },
    close() {
      fire.dispose()
      for (const { geometry, material } of parts) {
        geometry.dispose()
        material.dispose()
      }
    },
  }
}
