// The skin of a part that others hang on, and the way from a point to it.

import { between, cross, dot, less, middle } from './line.js'

/** Points on both sides of the nearest pair of rings that are searched too. */
const REACH = 2

/** What parts hang on: the rows of a plate, or the rings of a tube, which has an inside. */
export class Carrier {
  /**
   * @param {number[][][]} rows
   * @param {boolean} hollow whether the rows are rings round an inside
   */
  constructor(rows, hollow) {
    this.rows = rows
    /** The middle of each ring; a ring's first point is its last one again. */
    this.middles = hollow ? rows.map((ring) => middle(ring.slice(1))) : null
    this.least = [Infinity, Infinity, Infinity]
    this.most = [-Infinity, -Infinity, -Infinity]
    for (const row of rows)
      for (const p of row)
        for (let k = 0; k < 3; k++) {
          this.least[k] = Math.min(this.least[k], p[k])
          this.most[k] = Math.max(this.most[k], p[k])
        }
  }

  /** No point of it is nearer to `p`, squared. @param {number[]} p */
  apart(p) {
    let sum = 0
    for (let k = 0; k < 3; k++) sum += Math.max(this.least[k] - p[k], 0, p[k] - this.most[k]) ** 2
    return sum
  }

  /** The way from `p` to its nearest point; none where `p` lies inside. @param {number[]} p */
  way(p) {
    if (!this.middles) return this.#nearest(p, 0, this.rows.length)
    const { rows, middles } = this
    let best = Infinity
    let at = 0
    let f = 0
    for (let i = 0; i + 1 < middles.length; i++) {
      const axis = less(middles[i + 1], middles[i])
      const t = Math.max(0, Math.min(1, dot(less(p, middles[i]), axis) / (dot(axis, axis) || 1)))
      const off = less(p, between(middles[i], middles[i + 1], t))
      const far = dot(off, off)
      if (far < best) [best, at, f] = [far, i, t]
    }
    const centre = between(middles[at], middles[at + 1], f)
    const out = less(p, centre)
    const axis = less(middles[at + 1], middles[at])
    const beside = Math.abs(dot(out, axis) / (dot(axis, axis) || 1)) < 1e-3
    if (beside && this.#holds(at, f, centre, out, axis)) return null
    return this.#nearest(p, Math.max(0, at - REACH), Math.min(rows.length, at + 2 + REACH))
  }

  /**
   * Whether the ring at `f` between two rings lies outside `out`, seen from its middle.
   * @param {number} at
   * @param {number} f
   * @param {number[]} centre
   * @param {number[]} out
   * @param {number[]} axis
   */
  #holds(at, f, centre, out, axis) {
    const ring = this.rows[at].map((q, k) => less(between(q, this.rows[at + 1][k], f), centre))
    const across = cross(axis, out)
    for (let k = 0; k + 1 < ring.length; k++) {
      const a = dot(ring[k], across)
      const b = dot(ring[k + 1], across)
      if (a > 0 === b > 0) continue
      const edge = between(ring[k], ring[k + 1], a / (a - b))
      if (dot(edge, out) > 0 && dot(out, out) <= dot(edge, edge)) return true
    }
    return false
  }

  /** @param {number[]} p @param {number} from @param {number} to rows, the last one left out */
  #nearest(p, from, to) {
    let best = [0, 0, 0]
    let least = Infinity
    for (let i = from; i + 1 < to; i++) {
      const row = this.rows[i]
      const next = this.rows[i + 1]
      for (let j = 0; j + 1 < row.length; j++)
        for (const way of [
          toTriangle(p, row[j], row[j + 1], next[j]),
          toTriangle(p, row[j + 1], next[j], next[j + 1]),
        ]) {
          const far = dot(way, way)
          if (far < least) [least, best] = [far, way]
        }
    }
    return best
  }
}

/**
 * The way from `p` to the nearest point of a triangle (Ericson, Real-Time Collision Detection, 5.1.5).
 * @param {number[]} p
 * @param {number[]} a
 * @param {number[]} b
 * @param {number[]} c
 */
function toTriangle(p, a, b, c) {
  const ab = less(b, a)
  const ac = less(c, a)
  const ap = less(p, a)
  const d1 = dot(ab, ap)
  const d2 = dot(ac, ap)
  if (d1 <= 0 && d2 <= 0) return less(a, p)
  const bp = less(p, b)
  const d3 = dot(ab, bp)
  const d4 = dot(ac, bp)
  if (d3 >= 0 && d4 <= d3) return less(b, p)
  const vc = d1 * d4 - d3 * d2
  if (vc <= 0 && d1 >= 0 && d3 <= 0) return less(between(a, b, d1 / (d1 - d3)), p)
  const cp = less(p, c)
  const d5 = dot(ab, cp)
  const d6 = dot(ac, cp)
  if (d6 >= 0 && d5 <= d6) return less(c, p)
  const vb = d5 * d2 - d1 * d6
  if (vb <= 0 && d2 >= 0 && d6 <= 0) return less(between(a, c, d2 / (d2 - d6)), p)
  const va = d3 * d6 - d5 * d4
  if (va <= 0 && d4 - d3 >= 0 && d5 - d6 >= 0) return less(between(b, c, (d4 - d3) / (d4 - d3 + (d5 - d6))), p)
  const all = 1 / (va + vb + vc)
  const v = vb * all
  const w = vc * all
  return [a[0] + ab[0] * v + ac[0] * w - p[0], a[1] + ab[1] * v + ac[1] * w - p[1], a[2] + ab[2] * v + ac[2] * w - p[2]]
}
