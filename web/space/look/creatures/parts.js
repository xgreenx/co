// Parts that several kinds share.

/** @import { Body } from './body.js' */

/**
 * A mouth held open: a long pair of jaws below with teeth on the inside, a short pair above.
 * @param {Body} body
 * @param {number[]} at
 * @param {number} long
 * @param {number} r
 */
export function jaw(body, [x, y, z], long, r, teeth = 0) {
  /** @param {number} l @param {number} r @param {number} rise @param {number} wide */
  const pair = (l, r, rise, wide) => {
    const at = [
      [x, y, z, r],
      [x + l * 0.34, y + l * rise * 0.25, z + l * wide, r * 0.95],
      [x + l * 0.7, y + l * rise * 0.75, z + l * wide * 1.1, r * 0.6],
      [x + l * 0.88, y + l * rise * 1.25, z + l * wide * 0.45, 0.002],
    ]
    body.tube({ at, sides: 6, steps: 8 })
  }
  pair(long * 0.85, r, -0.42, 0.42)
  body.close(() => {
    pair(long * 0.58, r * 0.72, 0.3, 0.5)
    for (let i = 0; i < teeth; i++) {
      const at = [x + long * (0.3 + i * 0.17), y - long * (0.08 + i * 0.08), z + long * 0.36]
      body.spike({ at, to: [long * 0.08, long * 0.1, -long * 0.16], r: r * 0.38, hook: 0, sides: 4 })
    }
  })
}

const TURN = Math.PI * 2

/**
 * The same part `n` times in a ring round the height: the way out from the middle as `[cos, sin]`, and which one it is.
 * @param {number} n
 * @param {(c: number, s: number, i: number) => void} make
 */
export function round(n, make, from = 0) {
  for (let i = 0; i < n; i++) {
    const a = ((i + from) / n) * TURN
    make(Math.cos(a), Math.sin(a), i)
  }
}

/**
 * Plates over the back, each under the one before it: x, y, half height, half width, length.
 * @param {Body} body
 * @param {number[][]} list
 * @param {Partial<Parameters<Body['plate']>[0]>} more
 */
export function plates(body, list, more) {
  for (const [x, y, high, wide, long] of list) body.plate({ at: [x, y], r: [high, wide], long, ...more })
}

/**
 * Many small eyes, no two of one size: place and radius. A light body has the first two.
 * @param {Body} body
 * @param {number[][]} list
 */
export function eyes(body, list) {
  for (const [i, [x, y, z, r]] of list.entries()) {
    if (i < 2) body.lamp({ at: [x, y, z], r, sides: 7 })
    else body.close(() => body.lamp({ at: [x, y, z], r, sides: 5 }))
  }
}
