// Pods: each leaves a planet, flies once round it and burns into it as light. All bodies are one draw, all trails and
// lights another; the graphics card reckons their way from the moment they left.

import {
  BufferAttribute,
  DoubleSide,
  DynamicDrawUsage,
  Group,
  InstancedBufferAttribute,
  InstancedBufferGeometry,
  Mesh,
  Points,
  ShaderMaterial,
} from '../../three/three.js'
import { MIXED } from './square.js'

/** @import { Pod, Pods } from '../look.js' */

/** So many fly at once; the ones that left last stay. */
const MOST = 16
/** After so many seconds its light falls into the planet, and after so many nothing of it is left. */
const LANDS = 9
const LASTS = 11.5
/** The lights of a trail; one more is the pod's own, and the last one is the light on the planet. */
const TRAIL = 80
/** How much of the way it covers. */
const REACH = 0.16

/** The way: `s` from 0, on the ground, to 1, in the ground; the planet's radius is 1. */
const WAY = `
attribute vec4 planet;
attribute vec2 flight;
uniform float now;
const float LANDS = ${LANDS.toFixed(1)};
const float LASTS = ${LASTS.toFixed(1)};
const float REACH = ${REACH};
vec3 way(float s) {
  float lean = flight.y * 6.2831853, tilt = .35 + .5 * fract(flight.y * 7.);
  vec3 u = vec3(cos(lean), 0., sin(lean));
  vec3 v = normalize(cross(u, vec3(0., cos(tilt), 0.) + cross(u, vec3(0., 1., 0.)) * sin(tilt)));
  float turn = s * 5.6 + .5 * s * s;
  // At 1 the sine may fall just below 0, which pow does not take.
  float high = .97 + .95 * pow(max(sin(3.14159265 * min(s, 1.)), 0.), .7);
  return (u * cos(turn) + v * sin(turn)) * high;
}
// It rises slowly and falls fast.
float gone(float age) {
  float t = clamp(age / LANDS, 0., 1.);
  return mix(t, t * t, .45);
}
// A planet lets light through and hides nothing by itself: what is behind it goes out here.
float clear(vec3 at) {
  vec3 ray = at - cameraPosition, to = planet.xyz - cameraPosition;
  float along = dot(to, ray) / dot(ray, ray);
  return along < 1. ? smoothstep(.93, 1.02, length(to - ray * along) / planet.w) : 1.;
}`

const BODY = `
attribute float glow;
uniform float grown;
varying vec3 w;
varying float hot;
varying float lit;
void main() {
  float age = now - flight.x, s = gone(age);
  vec3 at = way(s), ahead = normalize(way(s + .004) - at), side = normalize(cross(ahead, at)), up = cross(side, ahead);
  float size = grown * smoothstep(0., .05, s) * (1. - smoothstep(.97, 1., s)) * clear(planet.xyz + at * planet.w);
  vec3 world = planet.xyz + at * planet.w + (side * position.x + up * position.y + ahead * position.z) * size;
  hot = smoothstep(.80, .99, s);
  lit = glow;
  w = world;
  gl_Position = projectionMatrix * viewMatrix * vec4(world, 1.);
}`

const SKIN = `
varying vec3 w;
varying float hot;
varying float lit;
void main() {
  vec3 n = normalize(cross(dFdx(w), dFdy(w)));
  if (dot(n, cameraPosition - w) < 0.) n = -n;
  // The light of the sun, which stands in the middle, and a little from the side of the viewer.
  float sun = max(dot(n, normalize(-w)), 0.), near = max(dot(n, normalize(cameraPosition - w)), 0.);
  vec3 c = vec3(.42, .47, .52) * (.12 + .95 * sun + .28 * near);
  c = mix(c, vec3(.62, .90, 1.), lit);
  gl_FragColor = vec4(mix(c, vec3(1., .86, .62), hot * .85), 1.);
}`

const LIGHT = `
attribute float nth;
uniform float grown, height, dots;
varying vec4 c;
varying float ring;
void main() {
  float age = now - flight.x, wide = 0.;
  vec3 at = vec3(0.);
  ring = -1.;
  if (nth < ${TRAIL}.) {
    // The lights hang along the way behind the pod, close enough to touch; each further one is thinner and fainter.
    float old = nth / ${TRAIL}., s = gone(age) - old * REACH + max(age - LANDS, 0.) * .06, hot = smoothstep(.78, 1., s);
    at = way(s) * planet.w + planet.xyz;
    at -= normalize(way(s + .004) - way(s)) * grown * .9;
    float on = smoothstep(.0, .05, s) * step(s, .999) * (1. - smoothstep(LANDS, LANDS + 1.4, age));
    wide = max(grown * mix(.62, .2, old) * (1. + hot), 1.6 * REACH / ${TRAIL}. * 6. * planet.w);
    c = vec4(mix(vec3(.38, .72, .95), vec3(1., .78, .46), hot), 0.) * on * (1. - old) * (1. - old) * mix(.55, .9, hot);
  } else if (nth < ${TRAIL + 1}.) {
    float s = gone(age), hot = smoothstep(.80, 1., s);
    at = way(s) * planet.w + planet.xyz;
    wide = grown * mix(1.1, 3.4, hot);
    c = vec4(mix(vec3(.30, .55, .72), vec3(1., .84, .58), hot), 0.) * smoothstep(0., .04, s) * step(s, .999) * mix(.35, .95, hot);
  } else {
    // Where it fell the light spreads over the ground and goes out.
    float t = clamp((age - LANDS) / (LASTS - LANDS), 0., 1.);
    at = way(1.) * 1.06 * planet.w + planet.xyz;
    wide = planet.w * mix(.25, .65, sqrt(t));
    ring = t;
    c = vec4(1., .88, .66, 0.) * step(LANDS, age) * (1. - t) * (1. - t);
  }
  c *= clear(at);
  gl_Position = projectionMatrix * viewMatrix * vec4(at, 1.);
  float px = wide * projectionMatrix[1][1] * height / gl_Position.w;
  // A light under a dot in size gives its strength instead.
  c *= min(px / 1.5, 1.);
  gl_PointSize = max(px, 1.5) * dots;
  if (c.r <= .002) gl_Position = vec4(2., 2., 2., 1.);
}`

const SPOT = `
varying vec4 c;
varying float ring;
void main() {
  float r = length(gl_PointCoord - .5) * 2.;
  if (r > 1.) discard;
  float soft = exp(-4.5 * r * r) - .011;
  float off = (r - .15 - .75 * ring) * 9.;
  if (ring >= 0.) soft = soft * (1. - ring) + .5 * exp(-off * off) * (1. - smoothstep(.85, 1., r));
  gl_FragColor = c * soft;
}`

/** A hull of six sides, pointed at the front, with a hot mouth at the back and three fins; it is 2 long. */
function hull() {
  /** How far along, how wide. */
  const rings = [
    [-0.8, 0.14],
    [-0.62, 0.24],
    [0.1, 0.27],
    [0.62, 0.15],
    [1, 0],
  ]
  /** @type {number[]} */
  const places = []
  /** @type {number[]} */
  const glow = []
  /** @param {number[][]} corners @param {number} hot */
  const face = (corners, hot) => {
    places.push(...corners.flat())
    glow.push(...corners.map(() => hot))
  }
  /** @param {number[]} ring @param {number} side */
  const corner = ([along, wide], side) => {
    const turn = (side / 6) * 2 * Math.PI
    return [Math.cos(turn) * wide, Math.sin(turn) * wide, along]
  }
  for (let side = 0; side < 6; side++) {
    for (let i = 0; i + 1 < rings.length; i++) {
      const [a, b, c, d] = [
        corner(rings[i], side),
        corner(rings[i], side + 1),
        corner(rings[i + 1], side),
        corner(rings[i + 1], side + 1),
      ]
      face([a, b, d], 0)
      if (rings[i + 1][1]) face([a, d, c], 0)
    }
    face([[0, 0, -0.7], corner(rings[0], side + 1), corner(rings[0], side)], 1)
  }
  for (let fin = 0; fin < 3; fin++) {
    const turn = ((fin + 0.25) / 3) * 2 * Math.PI
    /** @param {number} out @param {number} along */
    const at = (out, along) => [Math.cos(turn) * out, Math.sin(turn) * out, along]
    face([at(0.22, 0.05), at(0.62, -0.85), at(0.2, -0.62)], 0)
  }
  return { places: new Float32Array(places), glow: new Float32Array(glow) }
}

/** The pods of the space. @returns {Pods} */
export function pods() {
  const planets = new InstancedBufferAttribute(new Float32Array(MOST * 4), 4).setUsage(DynamicDrawUsage)
  /** When it left, and its seed. */
  const flights = new InstancedBufferAttribute(new Float32Array(MOST * 2), 2).setUsage(DynamicDrawUsage)
  const uniforms = { now: { value: 0 }, grown: { value: 1 }, height: { value: 1 }, dots: { value: 1 } }

  const made = hull()
  const bodies = new InstancedBufferGeometry()
  bodies.setAttribute('position', new BufferAttribute(made.places, 3))
  bodies.setAttribute('glow', new BufferAttribute(made.glow, 1))
  const lights = new InstancedBufferGeometry()
  lights.setAttribute(
    'nth',
    new BufferAttribute(
      Float32Array.from({ length: TRAIL + 2 }, (_, i) => i),
      1,
    ),
  )
  lights.setDrawRange(0, TRAIL + 2)
  for (const geometry of [bodies, lights]) {
    geometry.setAttribute('planet', planets)
    geometry.setAttribute('flight', flights)
    geometry.instanceCount = 0
  }

  const metal = new ShaderMaterial({ uniforms, vertexShader: WAY + BODY, fragmentShader: SKIN, side: DoubleSide })
  const shine = new ShaderMaterial({ ...MIXED, uniforms, vertexShader: WAY + LIGHT, fragmentShader: SPOT })
  const flown = new Mesh(bodies, metal)
  const shown = new Points(lights, shine)
  shown.renderOrder = 4
  const object = new Group()
  object.visible = false
  for (const one of [flown, shown]) {
    one.frustumCulled = false
    object.add(one)
  }
  shown.onBeforeRender = (renderer) => {
    uniforms.dots.value = renderer.getPixelRatio()
  }

  return {
    object,
    lasts: LASTS,
    frame(all, size, height, seconds) {
      const flying = all.filter(({ since }) => seconds >= since && seconds < since + LASTS).slice(-MOST)
      object.visible = flying.length > 0
      if (!flying.length) return
      flying.forEach(({ at, radius, since, seed }, i) => {
        planets.setXYZW(i, at.x, at.y, at.z, radius)
        flights.setXY(i, since, seed)
      })
      planets.needsUpdate = true
      flights.needsUpdate = true
      bodies.instanceCount = flying.length
      lights.instanceCount = flying.length
      uniforms.now.value = seconds
      uniforms.grown.value = size
      uniforms.height.value = height
    },
    close() {
      for (const one of [bodies, lights, metal, shine]) one.dispose()
    },
  }
}
