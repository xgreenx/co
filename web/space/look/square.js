// Squares that face the viewer, and the ray through them in the unit ball of what they show.

import {
  CustomBlending,
  Matrix3,
  OneFactor,
  OneMinusSrcAlphaFactor,
  PlaneGeometry,
  Vector3,
} from '../../three/three.js'

export const square = new PlaneGeometry(2, 2)

/** @param {string} hex */
export const colour = (hex) =>
  new Vector3(...[1, 3, 5].map((at) => Number.parseInt(hex.slice(at, at + 2), 16) / 255))

/** Colours come multiplied by their cover, so light adds and matter covers in one draw. */
export const MIXED = /** @type {const} */ ({
  transparent: true,
  depthWrite: false,
  blending: CustomBlending,
  blendSrc: OneFactor,
  blendDst: OneMinusSrcAlphaFactor,
})

/** @param {number} wide how many radii the square reaches */
export const facing = (wide) => `
varying vec3 w;
varying vec2 v;
void main() {
  vec3 middle = (modelViewMatrix * vec4(0., 0., 0., 1.)).xyz;
  float radius = length(modelMatrix[0].xyz), away = length(middle);
  vec3 ahead = middle / away, right = normalize(cross(ahead, vec3(0., 1., 0.))), up = cross(right, ahead);
  v = position.xy * ${wide.toFixed(3)};
  vec3 at = middle + (right * v.x + up * v.y) * radius / sqrt(max(1. - radius * radius / (away * away), .05));
  w = transpose(mat3(viewMatrix)) * (at - viewMatrix[3].xyz);
  gl_Position = projectionMatrix * vec4(at, 1.);
}`

/** near: the point of the ray nearest to the middle; off: how far that is; along: the ray's direction. */
export const RAY = `
varying vec3 w;
varying vec2 v;
uniform vec3 mid;
uniform float size;
uniform mat3 back;
vec3 near, along;
float off;
void ray() {
  vec3 from = back * (cameraPosition - mid) / size;
  along = normalize(back * (w - cameraPosition));
  near = from - along * dot(from, along);
  off = length(near);
}`

const axis = new Vector3()
const one = new Matrix3()

/**
 * What undoes a stretch along the pull and a small bulge along the lean.
 * @param {Matrix3} out
 * @param {Vector3} pull
 * @param {Vector3} lean
 */
export function unstretch(out, pull, lean) {
  out.identity()
  for (const { way, much } of [{ way: pull, much: 0.34 }, { way: lean, much: 0.07 }]) {
    const long = way.length()
    if (long < 1e-4) continue
    const { x, y, z } = axis.copy(way).divideScalar(long)
    const grown = 1 + much * Math.min(long, 1)
    const across = Math.sqrt(grown)
    const d = 1 / grown - across
    one.set(across + d * x * x, d * x * y, d * x * z, d * x * y, across + d * y * y, d * y * z, d * x * z, d * y * z, across + d * z * z)
    out.premultiply(one)
  }
}
