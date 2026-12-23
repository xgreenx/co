// A planet of light: slow drops that melt together and part again. A task just begun is loose mist; one nearly done, a
// clear ball. The light along a ray through a soft drop has an exact sum, so no ray is walked step by step.

import {
  DataTexture,
  Group,
  LinearFilter,
  LinearMipmapLinearFilter,
  Matrix3,
  Matrix4,
  Mesh,
  RedFormat,
  RepeatWrapping,
  ShaderMaterial,
  Vector3,
  Vector4,
} from '../../three/three.js'
import { within } from '../../map/camera.js'
import { numbers } from '../numbers.js'
import { colour, facing, MIXED, RAY, square, unstretch } from './square.js'

/** @import { Planet } from '../look.js' */

const DROPS = 11
const WIDE = 128
/** The layers of the mist: how many knots each has across, and how much it counts. */
const LAYERS = /** @type {const} */ ([[4, 0.5], [8, 0.27], [16, 0.15], [32, 0.08]])

/** A cloud that goes on over all its edges. */
function mist() {
  const number = numbers(7)
  const sum = new Float32Array(WIDE * WIDE)
  for (const [knots, much] of LAYERS) {
    const grid = Float32Array.from({ length: knots * knots }, number)
    /** @param {number} x @param {number} y */
    const knot = (x, y) => grid[(y % knots) * knots + (x % knots)]
    for (let y = 0; y < WIDE; y++) {
      for (let x = 0; x < WIDE; x++) {
        const [i, u] = between((x / WIDE) * knots)
        const [j, v] = between((y / WIDE) * knots)
        const upper = knot(i, j) * (1 - u) + knot(i + 1, j) * u
        const lower = knot(i, j + 1) * (1 - u) + knot(i + 1, j + 1) * u
        sum[y * WIDE + x] += much * (upper * (1 - v) + lower * v)
      }
    }
  }
  const texture = new DataTexture(Uint8Array.from(sum, (one) => within((one - 0.2) / 0.6, 0, 1) * 255), WIDE, WIDE, RedFormat)
  texture.wrapS = RepeatWrapping
  texture.wrapT = RepeatWrapping
  texture.magFilter = LinearFilter
  texture.minFilter = LinearMipmapLinearFilter
  texture.generateMipmaps = true
  texture.needsUpdate = true
  return texture
}

/** The knot before a place, and how far it is on the soft way to the next. @param {number} at @returns {[number, number]} */
function between(at) {
  const knot = Math.floor(at)
  const part = at - knot
  return [knot, part * part * (3 - 2 * part)]
}

const DRAWN = `${RAY}
uniform vec4 drops[${DROPS}];
uniform mat3 turned;
uniform sampler2D cloud;
uniform float share, awake, stir, time, seed;
uniform vec3 warm, cool;
vec3 side;
float mist(vec3 at) {
  return texture2D(cloud, at.yz).r * side.x + texture2D(cloud, at.zx).r * side.y + texture2D(cloud, at.xy).r * side.z;
}
void main() {
  ray();
  if (off > 1.5) discard;
  float firm = smoothstep(.25, .92, share), px = fwidth(off), ball = smoothstep(1. + px, 1. - px, off);
  float deep = sqrt(max(1. - off * off, 0.));
  vec3 toSun = normalize(-mid), at = turned * near;
  side = turned * along;
  side *= side;
  side *= side;
  side /= side.x + side.y + side.z;
  float broad = mist(at * .21 + vec3(seed, time * .008, 0.));
  float fine = mist(at * .55 + vec3(0., seed, -time * .013) + (broad - .5) * .35), fog = broad * .55 + fine * .45;
  // The drops of a cloud are frayed; those of a firm ball are nearly round.
  vec3 from = near + (vec3(broad, fog, fine) - .5) * mix(.75, .07, firm);
  float full = 0., glow = 0., hot = 0.;
  vec3 slope = vec3(0.);
  for (int i = 0; i < ${DROPS}; i++) {
    vec3 d = drops[i].xyz - from;
    float s = drops[i].w, ahead = dot(d, along);
    d -= along * ahead;
    float r = dot(d, d) / (s * s), a = exp(-r), front = clamp(.62 - .5 * ahead, .18, 1.1);
    full += a;
    hot += a * a * front;
    glow += exp(-r * .16) * front;
    slope += a / s * d;
  }
  float soft = mix(.9, .10, firm), skin = smoothstep(.5 - soft * .5, .5 + soft * .5, full), high = clamp((full - .42) * .8, 0., 1.);
  vec3 n = normalize(-slope / (length(slope) + .2) * (1.02 - high) - along * (.2 + high));
  float lit = .5 + .5 * dot(n, toSun), rim = pow(1. - high, 2.2);
  vec3 drop = cool * vec3(.15, .19, .25) * (.5 + lit)
    + mix(cool * vec3(.86, .92, 1.), warm, clamp(hot * 1.9, 0., 1.)) * (1. - exp(-hot * 1.7)) * (.84 + .16 * stir)
    + cool * rim * lit * lit * .38;
  vec3 shed = mix(cool * vec3(.75, .86, 1.), warm, clamp(glow * .16, 0., .8)) * glow * glow * (.024 + .018 * stir) * (.45 + 1.1 * fog);

  float fade = smoothstep(1.32, .30, off + (fog - .5) * 1.3), wisp = smoothstep(.30, .86, fog * .72 + full * .34) * fade;
  vec3 light = mix(cool * vec3(.8, .9, 1.), warm, clamp(hot * 1.3 + wisp * .25, 0., 1.)) * (1. - exp(-(.14 + .30 * lit + .62 * hot + .25 * stir)));
  vec4 loose = vec4(light * .95 * wisp + shed * fade * .5, wisp * .42);

  vec3 N = near - along * deep;
  float edge = pow(1. - deep, 3.), day = .5 + .5 * dot(N, toSun);
  vec3 solid = cool * vec3(.022, .032, .05) * (.6 + day) + shed * (1. - .85 * skin) * smoothstep(0., .75, deep) + drop * skin * (.7 + .3 * deep)
    + cool * edge * (.06 + .62 * day * day) + warm * pow(max(dot(reflect(along, N), toSun), 0.), 40.) * .30;
  vec4 clear = vec4(solid, .90) * ball;
  clear.rgb += cool * vec3(.8, .9, 1.) * exp(-max(off - 1., 0.) * 13.) * (1. - ball) * (.05 + .12 * day);

  gl_FragColor = mix(loose, clear, firm);
  gl_FragColor.rgb *= mix(.38, 1., awake);
}`

/** One picture and one program for all of them, made with the first and dropped with the last. */
let cloud = /** @type {{ texture: DataTexture, users: number } | undefined} */ (undefined)

/** @param {{ radius: number, seed: number }} of @returns {Planet} */
export function drops({ radius, seed }) {
  cloud ??= { texture: mist(), users: 0 }
  cloud.users++
  const shared = cloud
  const number = numbers(seed * 7919 + 1)
  const own = Array.from({ length: DROPS }, () => ({
    rises: 0.16 + 0.17 * number(),
    rounds: (0.07 + 0.09 * number()) * (number() < 0.5 ? 1 : -1),
    from: number() * 2 * Math.PI,
    turned: number() * 2 * Math.PI,
    wide: 0.18 + 0.46 * number(),
    large: 0.15 + 0.15 * number(),
  }))
  const uniforms = {
    drops: { value: own.map(() => new Vector4()) },
    turned: { value: new Matrix3() },
    back: { value: new Matrix3() },
    mid: { value: new Vector3() },
    size: { value: radius },
    cloud: { value: shared.texture },
    share: { value: 0 },
    awake: { value: 1 },
    stir: { value: 0 },
    time: { value: 0 },
    seed: { value: number() },
    warm: { value: colour('#fff1dc') },
    cool: { value: colour('#a9c0d8') },
  }
  const material = new ShaderMaterial({ ...MIXED, uniforms, vertexShader: facing(1.55), fragmentShader: DRAWN })
  const body = new Mesh(square, material)
  body.frustumCulled = false
  const group = new Group()
  group.add(body)
  group.scale.setScalar(radius)
  const at = new Vector3()
  const turn = new Matrix4()
  let awake = 1
  let before = /** @type {number | undefined} */ (undefined)
  let run = 0

  return {
    group,
    part(share) {
      uniforms.share.value = share
    },
    wake(now) {
      awake = now ? 1 : 0
    },
    move(touch) {
      const dt = touch.time - (before ?? touch.time)
      if (before === undefined) uniforms.awake.value = awake
      before = touch.time
      run += dt * (1 + 2.6 * touch.stir)
      uniforms.awake.value += (awake - uniforms.awake.value) * Math.min(1, dt * 2)
      const loose = 1 - within((uniforms.share.value - 0.2) / 0.7, 0, 1)
      own.forEach((one, i) => {
        const y = Math.sin(run * one.rises + one.from) * (0.56 + 0.12 * loose)
        const angle = run * one.rounds + one.turned
        const out = one.wide * (1 + 0.45 * loose) * Math.sqrt(Math.max(0.2, 1 - y * y * 0.9))
        at.set(out * Math.cos(angle), y, out * Math.sin(angle)).applyQuaternion(touch.turn)
        // It gathers at his hand, and trails behind a pull.
        at.addScaledVector(touch.lean, 0.24 + 0.1 * loose).addScaledVector(touch.pull, -0.3)
        at.clampLength(0, 0.7 + 0.22 * loose)
        const breath = 1 + 0.07 * Math.sin(run * 0.5 + one.turned)
        uniforms.drops.value[i].set(at.x, at.y, at.z, one.large * (1 + 0.75 * loose) * breath)
      })
      uniforms.turned.value.setFromMatrix4(turn.makeRotationFromQuaternion(touch.turn)).transpose()
      unstretch(uniforms.back.value, touch.pull, touch.lean)
      group.getWorldPosition(uniforms.mid.value)
      uniforms.stir.value = touch.stir
      uniforms.time.value = run
    },
    close() {
      material.dispose()
      if (--shared.users) return
      shared.texture.dispose()
      if (cloud === shared) cloud = undefined
    },
  }
}
