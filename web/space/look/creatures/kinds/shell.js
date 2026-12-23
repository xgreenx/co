// The broad one: overlapping plates to both sides, a torn hem round them, thorns, great jaws and a train of threads.

import { eyes, jaw, plates } from '../parts.js'

/** @import { Body } from '../body.js' */
/** @import { Kind } from '../herd.js' */

/** @typedef {{ n: number, x: number, wide: number, long: number, deep: number, torn: number, sway: number }} Hem */

/** The torn hem round the body. @param {Body} body @param {Hem} of */
const hem = (body, { n, x: cx, wide, long, deep, torn, sway }) =>
  body.sheet({
    nu: 4,
    nv: n,
    at: (u, v) => {
      const a = v * Math.PI * 2,
        r =
          0.76 +
          0.46 *
            u *
            (1 +
              0.14 * Math.cos(a * 11) +
              torn *
                (0.3 * Math.pow(Math.abs(Math.sin(a * 5.5 + 0.4)), 3) -
                  0.34 * Math.pow(Math.abs(Math.sin(a * 8.5 + 1.2)), 5)))
      return [cx + Math.cos(a) * long * r, 0.06 - deep * u * u, Math.sin(a) * wide * r]
    },
    sway: (u) => sway * u * u,
    lag: (u, v) => Math.sin(v * Math.PI * 2) * 2.6 + v * 6.28318 * 3,
    glow: (u, v) => 0.1 + 0.55 * Math.pow(u, 4) + 0.16 * Math.pow(Math.abs(Math.cos(v * Math.PI * 11)), 10),
    thin: true,
  })

/** @type {Kind} */
export const shell = {
  kind: 'shell',
  sign: [
    [0, 0.35, 0.3],
    [-0.7, -0.35, 0.15],
    [0, -0.6, 0.15],
    [0.7, -0.35, 0.15],
  ],
  earth: 0,
  fine: 1.05,
  size: 1.75,
  tempo: 0.2,
  wild: 0.9,
  grown: 0.022,
  build(body) {
    body.tube({
      at: [
        [0.84, 0.02, 0, 0.06],
        [0.7, 0.05, 0, 0.17],
        [0.44, 0.08, 0, 0.24],
        [0.08, 0.1, 0, 0.27],
        [-0.3, 0.08, 0, 0.25],
        [-0.6, 0.05, 0, 0.18],
        [-0.84, 0.03, 0, 0.12],
        [-0.94, 0.02, 0, 0.05],
      ],
      flat: 2.3,
      bands: 6,
      ridge: 0.1,
      sides: 12,
      steps: 24,
    })
    plates(
      body,
      [
        [0.84, 0.06, 0.17, 0.34, 0.42],
        [0.58, 0.09, 0.24, 0.47, 0.5],
        [0.24, 0.12, 0.29, 0.55, 0.54],
        [-0.12, 0.12, 0.29, 0.55, 0.54],
        [-0.46, 0.08, 0.23, 0.45, 0.48],
        [-0.76, 0.05, 0.16, 0.29, 0.4],
      ],
      { turn: 1.15, beak: 1.3, flare: 0.95, nv: 13 },
    )
    body.both((body) => {
      for (const [x, y, z, ry, rz, long, tilt] of [
        [0.52, 0.02, 0.5, 0.13, 0.26, 0.36, 0.9],
        [0.18, 0.02, 0.66, 0.15, 0.28, 0.4, 1.1],
        [-0.18, 0.02, 0.66, 0.15, 0.27, 0.38, 1.1],
        [-0.5, 0.02, 0.5, 0.12, 0.22, 0.34, 1],
      ])
        body.plate({ at: [x, y, z], r: [ry, rz], long, turn: 1.7, beak: 0.9, flare: 0.4, tilt, nu: 2, nv: 7 })
    })
    body.tube({
      at: [
        [1.58, -0.24, 0, 0.07],
        [1.44, -0.16, 0, 0.2],
        [1.18, -0.04, 0, 0.24],
        [0.76, 0.05, 0, 0.1],
      ],
      end: true,
      flat: 1.25,
      bands: 3,
      ridge: 0.35,
      sides: 8,
      steps: 9,
    })
    body.plate({ at: [1.5, -0.08], r: [0.18, 0.27], long: 0.46, turn: 1.4, beak: 1.4, flare: 0.7 })
    for (const z of [-0.12, 0.15]) body.spike({ at: [1.22, 0.12, z], to: [-0.34, 0.3, z * 1.6], r: 0.055, hook: 0.4 })
    hem(body, { n: 54, x: -0.06, wide: 0.86, long: 0.88, deep: 0.24, torn: 1, sway: 0.22 })
    for (const [x, y, h, z] of [
      [0.3, 0.5, 0.42, 0.05],
      [-0.06, 0.6, 0.66, -0.07],
      [-0.42, 0.57, 0.56, 0.08],
      [-0.76, 0.42, 0.4, -0.05],
    ])
      body.spike({ at: [x, y - 0.1, z], to: [-0.4, h, z * 2], r: 0.085, hook: 0.5 })
    body.tube({
      at: [
        [-0.86, 0.02, 0, 0.09],
        [-1.24, 0.1, 0, 0.078],
        [-1.64, 0.12, 0, 0.058],
        [-2.04, 0.04, 0, 0.036],
        [-2.4, -0.02, 0, 0.006],
      ],
      bands: 9,
      ridge: 0.7,
      sides: 6,
      steps: 27,
    })
    for (const [x, y] of [
      [-1.16, 0.1],
      [-1.5, 0.14],
      [-1.84, 0.09],
    ])
      body.spike({ at: [x, y, 0], to: [-0.18, 0.2, 0.03], r: 0.036 })
    body.both((body) => {
      eyes(body, [
        [1.45, -0.08, 0.215, 0.058],
        [1.3, 0.0, 0.275, 0.044],
        [1.56, -0.17, 0.14, 0.034],
        [1.38, -0.18, 0.245, 0.032],
        [1.2, -0.08, 0.3, 0.026],
        [1.5, -0.02, 0.12, 0.022],
      ])
      jaw(body, [1.46, -0.3, 0.11], 0.8, 0.105, 3)
      body.close((body) => jaw(body, [1.52, -0.32, 0.04], 0.42, 0.052))
      for (const [x, z, r, l] of [
        [0.62, 0.58, 0.07, 0.4],
        [0.3, 0.78, 0.085, 0.56],
        [-0.08, 0.82, 0.09, 0.6],
        [-0.46, 0.7, 0.078, 0.5],
        [-0.76, 0.44, 0.06, 0.4],
      ]) {
        body.lamp({ at: [x, 0.02, z], r: [r * 1.2, r * 0.8, r], sides: 8 })
        body.spike({
          at: [x - 0.14, 0.02, z - 0.02],
          to: [-0.34, 0.04, l * (0.8 + ((x * 7.3 + 9) % 1) * 0.7)],
          r: 0.078,
          hook: 0.3,
        })
        body.close((body) =>
          body.spike({
            at: [x + 0.06, -0.02, z - 0.02],
            to: [-0.1, -0.08, l * (0.35 + ((x * 3.1 + 9) % 1) * 0.4)],
            r: 0.052,
            hook: 0.3,
          }),
        )
      }
      body.wing({
        root: [0.44, 0.02, 0.52],
        lead: [
          [0.62, 0.02, 0.5],
          [0.76, 0.06, 0.98],
          [0.46, 0.06, 1.44],
          [-0.26, 0, 1.84],
        ],
        trail: [
          [0.22, 0.01, 0.56],
          [0.1, 0.01, 0.92],
          [-0.1, 0.01, 1.32],
          [-0.3, 0, 1.8],
        ],
        ribs: 6,
        steps: 28,
        across: 3,
        torn: 1.2,
      })
      body.wing({
        root: [-0.52, 0.02, 0.44],
        lead: [
          [-0.42, 0.02, 0.46],
          [-0.54, 0.04, 0.72],
          [-0.82, 0.04, 0.98],
          [-1.28, 0, 1.12],
        ],
        trail: [
          [-0.7, 0.01, 0.32],
          [-0.9, 0.01, 0.54],
          [-1.1, 0.01, 0.8],
          [-1.3, 0, 1.08],
        ],
        ribs: 4,
        lag: 1.2,
        steps: 20,
        across: 3,
        torn: 1.3,
      })
      for (const [z, l, lag] of [
        [0.14, 1.35, 0.9],
        [0.3, 1.0, 1.9],
      ])
        body.close((body) =>
          body.feeler({
            at: [
              [-0.74, -0.03, z, 0.046],
              [-0.8 - l * 0.35, -0.16, z * 1.8, 0.036],
              [-0.8 - l * 0.7, -0.18, z * 1.9, 0.022],
              [-0.8 - l, -0.06, z * 1.3, 0.003],
            ],
            lag,
            steps: 11,
          }),
        )
    })
  },
}
