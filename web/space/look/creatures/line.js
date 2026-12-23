// Points and smooth lines, as plain numbers: a body has thousands of them.

/**
 * A smooth line through `points`, at `t` from 0 to 1. What a point holds beside its place, such as a width, goes along.
 * @param {number[][]} points
 * @param {number} t
 */
export function along(points, t) {
  const last = points.length - 1
  const place = Math.min(t * last, last - 1e-6)
  const i = Math.floor(place)
  const f = place - i
  /** @param {number} k */
  const at = (k) => points[Math.max(0, Math.min(last, k))]
  const [a, b, c, d] = [at(i - 1), at(i), at(i + 1), at(i + 2)]
  return b.map(
    (_, k) =>
      0.5 *
      (2 * b[k] +
        (c[k] - a[k]) * f +
        (2 * a[k] - 5 * b[k] + 4 * c[k] - d[k]) * f * f +
        (3 * b[k] - a[k] - 3 * c[k] + d[k]) * f * f * f),
  )
}

/** @param {number[]} a @param {number[]} b */
export const less = (a, b) => [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
/** @param {number[]} a @param {number[]} b */
export const dot = (a, b) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
/** @param {number[]} a @param {number[]} b */
export const cross = (a, b) => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
/** @param {number[]} a @param {number[]} b @param {number} t */
export const between = (a, b, t) => [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
/** One unit long; nothing stays nothing. @param {number[]} a */
export function unit(a) {
  const long = Math.hypot(a[0], a[1], a[2]) || 1
  return [a[0] / long, a[1] / long, a[2] / long]
}
/** The middle of some points. @param {number[][]} points */
export function middle(points) {
  const sum = [0, 0, 0]
  for (const p of points) for (let k = 0; k < 3; k++) sum[k] += p[k]
  return sum.map((v) => v / points.length)
}
