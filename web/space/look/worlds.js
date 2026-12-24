// Planets lit by the sun, a kind for each task. Each is one plate that faces the viewer; its shader finds where a ray
// meets the ball, the air and what circles it, so every edge is smooth and a belt passes behind the ball and before it.
// A task just begun is a torn cloud, one that is done a clear ball.

import {
  Camera,
  Group,
  LinearFilter,
  LinearMipmapLinearFilter,
  Matrix3,
  Matrix4,
  Mesh,
  Scene,
  ShaderMaterial,
  Vector3,
  WebGLCubeRenderTarget,
} from '../../three/three.js'
import { COLOURS, kind as kindOf } from '../../planets.js'
import { chipless, rested } from './chip.js'
import { GROUNDS, MIST, NOISE } from './grounds.js'
import { MIXED, square, unstretch } from './square.js'
import { tint } from './tint.js'

/** @import { WebGLRenderer } from 'three' */
/** @import { Kind } from '../../planets.js' */
/** @import { Planet } from '../look.js' */

/** Dots along a side of a painted cube, with a graphics chip and without. */
const SIDE = 192
/** The mist has no fine lines. */
const SOFT = 96
const COARSE = 48
/** How often a ray through the cloud looks at it. */
const STEPS = 9

const PLATE = `
uniform vec3 mid;
uniform float size, reach;
varying vec3 w;
void main() {
  vec3 to = cameraPosition - mid;
  float far = length(to), wide = min(.96, reach * size / far);
  vec3 z = to / far, x = normalize(cross(vec3(0., 1., 0.), z)), y = cross(z, x);
  w = mid + (x * position.x + y * position.y) * reach * size / sqrt(1. - wide * wide);
  gl_Position = projectionMatrix * viewMatrix * vec4(w, 1.);
}`

/** The dust that circles the violet one: ragged at both edges, drawn out along its way, thin in two lanes. */
const BELT = `
#define WOUND 90.
// The dust is read off the ground's own picture: \`along\` sets how fast it changes round the belt, \`away\` outwards.
float strewn(vec2 along, float away) {
  float a = away + along.y;
  return look(normalize(vec3(cos(a), along.x, sin(a)))).z;
}
float strands(float r, float a) {
  vec2 c = vec2(cos(a), sin(a));
  float broad = strewn(c * .25, r * .37), drawn = strewn(c * .43, r * 1.5), grain_ = strewn(c * 3., r * 6.7);
  float edge = r + (broad - .5) * .5, s = smoothstep(1.32, 1.66, edge) * (1. - smoothstep(1.72, 2.30, edge));
  s *= 1. - .85 * (1. - smoothstep(0., .055, abs(edge - 1.60 - .05 * drawn)));
  s *= 1. - .8 * (1. - smoothstep(0., .07, abs(edge - 1.93 + .06 * drawn)));
  return clamp(s * smoothstep(.26, .74, drawn * .7 + broad * .3) * (.62 + .55 * grain_), 0., 1.);
}
// Its inside turns faster. Two pictures take turns, each wound for 4 to 5 times WOUND seconds and unseen where it
// starts anew: the strands stay long and never close up.
float dust(vec2 p) {
  float r = length(p), a = atan(p.y, p.x) + time * .027 - r * 1.1, faster = (.06 / (r * sqrt(r)) - .027) * WOUND;
  float one = fract(time / WOUND), two = fract(time / WOUND + .5);
  return mix(strands(r, a + (one + 4.) * faster), strands(r, a + (two + 4.) * faster), abs(one * 2. - 1.));
}
vec4 belt(vec3 o, vec3 d, vec3 l, float t) {
  vec3 p = o + d * t;
  float r = length(p.xz);
  if (t < 0. || r > 2.36 || r < 1.05) return vec4(0.);
  float a = dust(p.xz), down = dot(p, l);
  float shade = down < 0. ? mix(.03, 1., smoothstep(.93, 1.06, length(p - l * down))) : 1.;
  vec3 c = mix(mix(vec3(1., .46, .62), vec3(1., .70, .46), smoothstep(1.35, 1.75, r)), vec3(.50, .36, 1.), smoothstep(1.70, 2.10, r));
  return vec4(c * a * 1.05 * shade * (.7 + 1.1 * pow(max(dot(d, l), 0.), 5.)), a * .52);
}`

/** One of the four sheets of gas that wind into the swirl. */
const SHEET = `
vec4 sheet(vec3 o, vec3 d, float high) {
  float t = (high - o.y) / d.y;
  vec3 p = o + d * t;
  float r = length(p.xz);
  if (t < 0. || r > 3.1) return vec4(0.);
  float a = atan(p.z, p.x) + 2.5 * log(r + .05) - time * .16;
  vec3 q = vec3(cos(a), 0., sin(a));
  vec4 c = look(normalize(q + vec3(0., r * .62 - .7 + high, 0.))), e = look(normalize(vec3(q.x, r * 1.9 - 2.6 + high * 3., q.z)));
  float arm = .5 + .5 * sin(a * 2. + c.x * 5.), body = smoothstep(.50, .98, r) * (1. - smoothstep(.95, 3.0, r));
  body *= body * .35 + .65;
  float thin = clamp(body * (smoothstep(.30, .72, c.x * .62 + e.x * .42) * (.35 + .85 * arm) + .16 * e.y), 0., 1.);
  vec3 tone = mix(mix(vec3(.93, 1., .90), vec3(.05, .62, .44), smoothstep(.5, 1.5, r)), vec3(.05, .20, .36), smoothstep(1.4, 2.7, r));
  return vec4(tone * thin * (.34 + 1.25 * e.y * exp(-r * .8) + .35 * exp(-r * 1.7)), thin * .46);
}`

/** The ground in the light, with its relief and its rim of air. */
const SOLID = (/** @type {string} */ belted) => `
    vec3 t1 = normalize(cross(n, abs(n.y) < .9 ? vec3(0., 1., 0.) : vec3(1., 0., 0.))), t2 = cross(n, t1);
    float e = max(.0045, px * 1.2), h0 = high(n);
    vec3 m = normalize(n - (t1 * (high(normalize(n + t1 * e)) - h0) + t2 * (high(normalize(n + t2 * e)) - h0)) / e * bump);
    m = spun(m, -spin);
    float front = clamp(dot(-d, ball), 0., 1.), sunny = max(dot(m, l), 0.) * smoothstep(-.12, .14, dot(ball, l)) * .995 + .005;
    ${belted}
    float gleam = max(dot(m, normalize(l - d)), 0.);
    glow += ground * sunny * 1.55 * white * mix(.62, 1., smoothstep(0., .55, front));
    glow += white * shine * (pow(gleam, 260.) * 1.3 + pow(gleam, 30.) * .13) * day;
    glow += AIR * pow(1. - front, 3.2) * HAZE.x * (day * 1.25 + .02);
    glow *= mix(.55, 1., firm);`

/** The air outside the edge, and the cloud that the ball still is. */
const AROUND = `
  vec3 beside = normalize(o + d * near);
  c.rgb += AIR * exp(-max(0., off - ball_) / ball_ * HAZE.z) * (1. - cover) * pow(max(0., 1. - smoothstep(1., reach, off / ball_ * mix(.8, 1., firm))), 1.5)
    * HAZE.y * (smoothstep(-.45, .55, dot(beside, l)) + .015) * firm;
  float loose = 1. - firm, wide = min(reach, 1.14);
  if (loose > .01 && off < wide) {
    float deep = sqrt(wide * wide - off * off), sum = 0., solid = cover > .5 ? hit : 1e9, jump = dice(ivec3(gl_FragCoord.xy, 7)) - .5;
    // Within a loop with a way out the chip doesn't know which size of the picture to read.
    float level = log2(max(1., px * float(textureSize(mist, 0).x) * .5));
    vec3 light = vec3(0.), from = 1.6 * normalize(torn - vec3(.5, .2, .4));
    for (int i = 0; i < steps; i++) {
      float t = near + deep * ((float(i) + jump * .35) * 2. / float(steps) - .89);
      if (t > solid) break;
      vec3 p = o + d * t;
      float r = length(p) / wide;
      vec3 q = spun(p, spin * .4 + twist * r);
      // Seen from two points outside the ball, a side of the mist for each planet: from its middle it would run out in rays.
      vec3 bend = textureLod(mist, q + from.yzx, level).rgb;
      float full = textureLod(mist, q * mix(vec3(.8, 1.5, .8), vec3(1.2, .8, 1.2), torn.x) + from + (bend - .5) * (1. + 1.4 * torn.z), level).a;
      float a = smoothstep(.36, .74, full + .22 - r * r * (.30 + .5 * bend.g)) * (1. - smoothstep(.72, 1., r)) * min(1., loose * 1.6);
      // Where it looks less often, each look counts for more.
      a = 1. - pow(1. - .52 * a, 9. / float(steps));
      float shone = .10 + .90 * smoothstep(-.65, .75, dot(p, l) / wide + (full - .5));
      light += (1. - sum) * a * mix(AIR * AIR * .8, mix(AIR, vec3(1.), .55), smoothstep(.42, .72, full)) * shone * 1.25;
      sum += (1. - sum) * a;
    }
    c = over(vec4(light, sum), c);
  }`

const SHEETS = `
  vec4 far = vec4(0.), close = vec4(0.);
  for (int i = 0; i < 4; i++) {
    float h = (float(i) - 1.5) * .085 * sign(o.y);
    vec4 s = sheet(o, d, h);
    if ((h - o.y) / d.y > near) far = over(s, far); else close = over(s, close);
  }
  // Two rays along its axis.
  vec3 g = cross(d, vec3(0., 1., 0.));
  float line = abs(dot(o, g)) / length(g), up = abs((o.y + d.y * near) / max(.05, 1. - d.y * d.y));
  float ray_ = (exp(-line * line * 1100.) * 2.4 + exp(-line * 15.) * .26) * (1. - smoothstep(.3, 3., up)) * step(.2, up) * (.82 + .18 * sin(time * 1.7 - up * 5.));
  float halo = exp(-max(0., off - ball_) * 5.2) * (1. - cover);
  c = over(c, far);
  c.rgb += vec3(1., .90, .66) * ray_ + vec3(.62, 1., .84) * halo * 1.15;
  c = over(close, c);
  c.rgb += vec3(.7, 1., .88) * halo * .55 + vec3(1., .98, .92) * cover * .5;`

/** @param {Kind} kind */
function drawn(kind) {
  const { high, lit, air, haze } = GROUNDS[kind]
  const [swirl, belted] = [kind === 'swirl', kind === 'violet']
  return `
#define AIR ${air}
#define HAZE vec3(${haze.map((one) => one.toFixed(3)).join()})
uniform samplerCube skin, mist;
uniform float time, size, reach, firm, spin, twist, awake;
uniform int steps;
uniform vec3 torn, white, mid, lit;
uniform mat3 turned;
varying vec3 w;
${NOISE}
vec4 look(vec3 p) { return textureCube(skin, p); }
vec4 over(vec4 a, vec4 b) { return a + b * (1. - a.a); }
float high(vec3 p) { ${high} }
${belted ? BELT : ''}${swirl ? SHEET : ''}
void main() {
  // All in the planet's own axes, its radius being 1.
  vec3 o = turned * (cameraPosition - mid) / size, d = normalize(turned * (w - cameraPosition)), l = normalize(turned * (lit - mid));
  float near = -dot(o, d), off = sqrt(max(0., dot(o, o) - near * near)), ball_ = ${swirl ? '.36' : 'mix(.52, 1., firm)'};
  float px = max(fwidth(off), 1e-5), cover = 1. - smoothstep(ball_ - px, ball_ + px * .2, off), hit = near - sqrt(max(0., ball_ * ball_ - off * off));
  vec4 c = vec4(0.);
  if (cover > 0.) {
    vec3 ball = normalize(o + d * hit), n = spun(ball, spin), to = spun(l, spin), ground = vec3(0.), glow = vec3(0.);
    float bump = 0., shine = 0., day = smoothstep(-.18, .32, dot(ball, l));
    {${lit}
    }
    ${swirl ? '' : SOLID(belted ? 'float cut = -ball.y / l.y; if (cut > 0.) sunny *= 1. - .8 * dust((ball + l * cut).xz);' : '')}
    c = vec4(glow, 1.) * cover;
  }
  ${swirl ? SHEETS : AROUND}
  ${belted ? 'float t = -o.y / d.y; vec4 r = belt(o, d, l, t) * smoothstep(.35, .8, firm); c = cover > 0. && t > hit ? over(c, r) : over(r, c);' : ''}
  if (max(c.a, max(c.r, max(c.g, c.b))) < .002) discard;
  c.rgb *= 1. - smoothstep(reach * .94, reach, off);
  gl_FragColor = vec4((1. - exp(-c.rgb * 1.25)) * mix(.4, 1., awake), min(c.a, 1.));
  #include <colorspace_fragment>
}`
}

/** @typedef {{ cube: WebGLCubeRenderTarget, users: number, painted: Promise<void> }} Skin */

/** A kind is painted once for all its planets, the mist once for all. @type {WeakMap<WebGLRenderer, Map<Kind | 'mist', Skin>>} */
const skins = new WeakMap()

/** @param {WebGLRenderer} renderer @param {Kind | 'mist'} kind @returns {Skin} */
function skin(renderer, kind) {
  const all = skins.get(renderer) ?? new Map()
  skins.set(renderer, all)
  const known = all.get(kind)
  if (known) return known
  const cube = new WebGLCubeRenderTarget(chipless(renderer) ? COARSE : kind === 'mist' ? SOFT : SIDE, {
    generateMipmaps: true,
    minFilter: LinearMipmapLinearFilter,
    magFilter: LinearFilter,
    depthBuffer: false,
  })
  const made = { cube, users: 0, painted: paint(renderer, kind, cube) }
  all.set(kind, made)
  return made
}

/** @param {WebGLRenderer} renderer @param {Kind | 'mist'} kind @param {WebGLCubeRenderTarget} cube */
async function paint(renderer, kind, cube) {
  const brush = new ShaderMaterial({
    depthTest: false,
    depthWrite: false,
    uniforms: { side: { value: 0 } },
    vertexShader: 'varying vec2 v; void main() { v = position.xy; gl_Position = vec4(position.xy, 0., 1.); }',
    fragmentShader: `
varying vec2 v;
uniform int side;
${NOISE}
vec4 painted(vec3 p) { ${kind === 'mist' ? MIST : GROUNDS[kind].paint} }
void main() {
  vec3 p = side == 0 ? vec3(1., -v.y, -v.x) : side == 1 ? vec3(-1., -v.y, v.x) : side == 2 ? vec3(v.x, 1., v.y)
    : side == 3 ? vec3(v.x, -1., -v.y) : side == 4 ? vec3(v.x, -v.y, 1.) : vec3(-v.x, -v.y, -1.);
  gl_FragColor = clamp(painted(normalize(p)), 0., 1.);
}`,
  })
  const wall = new Mesh(square, brush)
  wall.frustumCulled = false
  const scene = new Scene().add(wall)
  const eye = new Camera()
  renderer.setRenderTarget(cube)
  const compiled = renderer.compileAsync(scene, eye)
  renderer.setRenderTarget(null)
  await compiled
  for (let side = 0; side < 6; side++) {
    brush.uniforms.side.value = side
    renderer.setRenderTarget(cube, side)
    renderer.render(scene, eye)
    renderer.setRenderTarget(null)
    // One side a turn, so that the page answers in between.
    await rested(renderer)
  }
  brush.dispose()
}

/** @param {{ id: string, seed: number, lit?: { x: number, y: number, z: number } }} of @returns {Planet} */
export function worlds({ id, seed, lit = { x: 0, y: 0, z: 0 } }) {
  const kind = kindOf(id)
  const { radius, reach, lean, spin } = GROUNDS[kind]
  /** Its own numbers, 0 to 1, say how its cloud is torn. @param {number} nth */
  const own = (nth) => (Math.sin(seed * 12.71 + nth * 4.13) * 9341.7) % 1 * 0.5 + 0.5
  const uniforms = {
    skin: { value: /** @type {WebGLCubeRenderTarget['texture'] | null} */ (null) },
    mist: { value: /** @type {WebGLCubeRenderTarget['texture'] | null} */ (null) },
    time: { value: 0 },
    mid: { value: new Vector3() },
    lit: { value: lit },
    size: { value: radius },
    reach: { value: reach },
    firm: { value: 0 },
    spin: { value: 0 },
    twist: { value: (own(0) < 0.5 ? -1 : 1) * (0.3 + 1.5 * own(1)) },
    torn: { value: new Vector3(own(2), own(3), own(4)) },
    white: tint.white,
    steps: { value: STEPS },
    awake: { value: 1 },
    turned: { value: new Matrix3() },
  }
  const material = new ShaderMaterial({ ...MIXED, uniforms, vertexShader: PLATE, fragmentShader: drawn(kind) })
  const body = new Mesh(square, material)
  body.frustumCulled = false
  const group = new Group()
  group.add(body)
  const leaning = new Matrix4().makeRotationX(lean[0]).multiply(new Matrix4().makeRotationZ(lean[1]))
  const turn = new Matrix4()
  const back = new Matrix3()
  let run = 600 * own(5)
  let awake = 1
  let before = /** @type {number | undefined} */ (undefined)
  let letGo = () => {}
  let closed = false

  return {
    group,
    radius,
    reach,
    tone: COLOURS[kind].bright,
    part(share) {
      const soft = Math.min(1, Math.max(0, (share - 0.1) / 0.8))
      uniforms.firm.value = soft * soft * (3 - 2 * soft)
    },
    grow(radius) {
      uniforms.size.value = radius
    },
    wake(now) {
      awake = now ? 1 : 0
    },
    async paint(renderer) {
      if (closed) return
      const mine = skin(renderer, kind)
      const mist = skin(renderer, 'mist')
      const both = /** @type {const} */ ([[kind, mine], ['mist', mist]])
      for (const [, one] of both) one.users++
      // A painting that still runs would fill the picture again.
      letGo = async () => {
        for (const [name, one] of both) {
          await one.painted
          if (--one.users) continue
          one.cube.dispose()
          skins.get(renderer)?.delete(name)
        }
      }
      uniforms.skin.value = mine.cube.texture
      uniforms.mist.value = mist.cube.texture
      if (chipless(renderer)) uniforms.steps.value = 3
      await Promise.all([mine.painted, mist.painted])
    },
    move(touch) {
      const dt = touch.time - (before ?? touch.time)
      if (before === undefined) uniforms.awake.value = awake
      before = touch.time
      run += dt * (1 + 2.6 * touch.stir)
      uniforms.awake.value += (awake - uniforms.awake.value) * Math.min(1, dt * 2)
      uniforms.time.value = run
      uniforms.spin.value = run * spin * 2 * Math.PI
      unstretch(back, touch.pull, touch.lean)
      turn.makeRotationFromQuaternion(touch.turn).multiply(leaning)
      uniforms.turned.value.setFromMatrix4(turn).transpose().multiply(back)
      group.getWorldPosition(uniforms.mid.value)
    },
    close() {
      closed = true
      letGo()
      material.dispose()
    },
  }
}
