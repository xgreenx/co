// The largest: a long plated body behind a round ruff of uneven bone rays with a torn membrane, lights in a row along
// its flanks, four slow fins of straight rays, a barbed tail.

import { along } from '../line.js'
import { eyes, jaw, plates } from '../parts.js'

/** @import { Kind } from '../herd.js' */

/** @type {Kind} */
export const crown = {
  kind: 'crown',
  sign: Array.from({ length: 5 }, (_, i) => [
    Math.sin(i * Math.PI * 0.4) * 0.72,
    Math.cos(i * Math.PI * 0.4) * 0.72,
    0.19,
  ]),
  earth: 0.3,
  fine: 1,
  size: 2.05,
  tempo: 0.2,
  wild: 0.8,
  grown: 0.018,
  build(body) {
    body.tube({
      at: [
        [0.94, -0.02, 0, 0.1],
        [0.8, 0.02, 0, 0.17],
        [0.6, 0.05, 0, 0.16],
        [0.4, 0.06, 0, 0.15],
        [0.14, 0.06, 0, 0.2],
        [-0.18, 0.04, 0, 0.21],
        [-0.52, 0.01, 0, 0.17],
        [-0.84, 0.0, 0, 0.115],
        [-1.16, 0.05, 0, 0.075],
        [-1.48, 0.15, 0, 0.045],
        [-1.76, 0.24, 0, 0.008],
      ],
      flat: 1.2,
      bands: 14,
      ridge: 0.34,
      sides: 8,
      steps: 42,
    })
    plates(
      body,
      [
        [1.02, 0.02, 0.14, 0.17, 0.26],
        [0.82, 0.05, 0.19, 0.23, 0.28],
        [0.2, 0.07, 0.22, 0.27, 0.32],
        [-0.06, 0.06, 0.24, 0.29, 0.34],
        [-0.34, 0.04, 0.22, 0.26, 0.32],
        [-0.62, 0.01, 0.165, 0.2, 0.28],
        [-0.9, 0.01, 0.115, 0.14, 0.24],
      ],
      { turn: 1.45, beak: 1, flare: 0.5, nv: 9 },
    )
    const RAYS = 11
    /** @param {number} i */
    const long = (i) => 0.86 + 0.3 * ((i * 0.618 + 0.2) % 1)
    /** @param {number} i */
    const tip = (i) => {
      const a = ((i + 0.22 * Math.sin(i * 2.4)) / RAYS) * Math.PI * 2
      return [a, long((i + RAYS) % RAYS)]
    }
    for (let i = 0; i < RAYS; i++) {
      const [a, l] = tip(i),
        y = Math.cos(a),
        z = Math.sin(a)
      /** @param {number} x @param {number} r @param {number} k */
      const at = (x, r, k) => [x, 0.06 + y * r * l, z * r * l, k]
      body.tube({
        at: [at(0.52, 0.14, 0.052), at(0.56, 0.5, 0.044), at(0.42, 0.86, 0.028), at(0.1, 1.2, 0.003)],
        sides: 5,
        steps: 8,
      })
      body.close((body) =>
        body.spike({
          at: [0.5, 0.06 + y * 0.62 * l, z * 0.62 * l],
          to: [0.16, y * 0.05, z * 0.05],
          r: 0.026,
          hook: 0,
          sides: 4,
        }),
      )
    }
    body.sheet({
      nu: 5,
      nv: 66,
      at: (u, v) => {
        const f = v * RAYS,
          i = Math.floor(f) % RAYS,
          k = f % 1,
          [a0, l0] = tip(i),
          [a1, l1] = tip(i + 1),
          a = a0 + (a1 - a0) * k,
          l = l0 + (l1 - l0) * k,
          hang = Math.pow(Math.sin(k * Math.PI), 0.6),
          r = (0.16 + u * (0.78 - 0.3 * hang - 0.16 * hang * ((i * 0.37 + 0.1) % 1))) * l
        return [
          along([[0.52], [0.56], [0.42], [0.1]], (r / l - 0.14) / 1.06)[0],
          0.06 + Math.cos(a) * r,
          Math.sin(a) * r,
        ]
      },
      glow: (u, v) =>
        0.34 * (1 - u) + 0.14 * Math.pow(u, 4) + 0.1 * Math.pow(Math.abs(Math.cos(v * RAYS * Math.PI)), 12),
      thin: true,
    })
    for (const [x, y, h] of [
      [0.06, 0.28, 0.24],
      [-0.22, 0.28, 0.34],
      [-0.5, 0.22, 0.28],
      [-0.78, 0.13, 0.22],
      [-1.1, 0.12, 0.18],
      [-1.4, 0.18, 0.14],
    ])
      body.spike({ at: [x, y, 0], to: [-0.22, h, ((x * 31) % 1) * 0.08], r: 0.044, hook: 0.5 })
    for (const s of [-1, 1]) body.spike({ at: [-1.64, 0.2, s * 0.01], to: [-0.16, 0.1, s * 0.22], r: 0.026, hook: 0.2 })
    body.both((body) => {
      eyes(body, [
        [0.92, 0.08, 0.13, 0.034],
        [0.84, 0.13, 0.15, 0.026],
        [0.97, 0.02, 0.11, 0.02],
        [0.88, 0.03, 0.18, 0.018],
        [0.8, 0.06, 0.2, 0.016],
      ])
      jaw(body, [0.9, -0.08, 0.08], 0.44, 0.06, 2)
      body.close((body) => jaw(body, [0.92, -0.1, 0.02], 0.24, 0.03))
      for (const [x, r] of [
        [0.2, 0.058],
        [-0.06, 0.068],
        [-0.32, 0.062],
        [-0.58, 0.05],
        [-0.82, 0.036],
      ]) {
        body.lamp({ at: [x, -0.06, 0.24], r: [r * 1.4, r * 0.8, r], sides: 7 })
        body.close((body) =>
          body.spike({ at: [x - 0.1, -0.02, 0.24], to: [-0.16, -0.02, 0.22 + r], r: 0.034, hook: 0.2, sides: 4 }),
        )
      }
      body.fin({
        root: [0.1, 0.12, 0.2],
        lead: [
          [0.24, 0.14, 0.19],
          [0.4, 0.3, 0.72],
          [0.46, 0.42, 1.26],
          [0.42, 0.48, 1.74],
        ],
        trail: [
          [-0.1, 0.1, 0.19],
          [-0.44, 0.16, 0.46],
          [-0.86, 0.2, 0.74],
          [-1.26, 0.2, 0.96],
        ],
        rays: 6,
        steps: 8,
      })
      body.fin({
        root: [-0.56, 0.05, 0.17],
        lead: [
          [-0.44, 0.06, 0.17],
          [-0.48, 0.08, 0.5],
          [-0.58, 0.08, 0.84],
          [-0.72, 0.04, 1.14],
        ],
        trail: [
          [-0.72, 0.04, 0.13],
          [-0.98, 0.04, 0.28],
          [-1.26, 0.02, 0.42],
          [-1.52, -0.02, 0.54],
        ],
        rays: 5,
        lag: 1.2,
        steps: 6,
      })
      for (const [x, l, lag] of [
        [0.3, 1.0, 0.4],
        [-0.1, 1.3, 1.4],
        [-0.48, 1.2, 2.5],
      ])
        body.feeler({
          at: [
            [x, -0.1, 0.1, 0.042],
            [x - 0.2 * l, -0.34 * l, 0.26, 0.032],
            [x - 0.62 * l, -0.52 * l, 0.28, 0.018],
            [x - l, -0.44 * l, 0.14, 0.003],
          ],
          lag,
          bands: 4,
          ridge: 0.4,
          steps: 10,
        })
    })
  },
}
