// A bell with a torn hem under a cap of plates, claws bent round the light it guards, a ring of small eyes, long
// jointed threads.

import { round } from '../parts.js'

/** @import { Kind } from '../herd.js' */

/** @type {Kind} */
export const bell = {
  kind: 'bell',
  sign: [
    [0, 0.38, 0.34],
    [-0.5, -0.45, 0.11],
    [0, -0.6, 0.11],
    [0.5, -0.45, 0.11],
  ],
  earth: 0.4,
  fine: 0.95,
  colours: [
    [0.005, 0.026, 0.027],
    [0.012, 0.04, 0.034],
    [0.22, 0.62, 0.58],
  ],
  size: 1.1,
  tempo: 0.5,
  wild: 0.5,
  grown: 0.018,
  build(body) {
    const TURN = Math.PI * 2
    // A stem carries the light and the claws, and a ring through the claws the outer threads.
    body.tube({
      at: [
        [0, 0.58, 0, 0.1],
        [0, 0.42, 0, 0.13],
        [0, 0.2, 0, 0.1],
        [0, -0.14, 0, 0.05],
      ],
      bands: 2,
      ridge: 0.3,
      sides: 7,
      steps: 6,
    })
    body.lamp({ at: [0, -0.06, 0], r: [0.21, 0.27, 0.21], sides: 13 })
    round(
      6,
      (c, s) => {
        body.tube({
          at: [
            [c * 0.05, 0.4, s * 0.05, 0.06],
            [c * 0.5, 0.0, s * 0.5, 0.054],
            [c * 0.5, -0.38, s * 0.5, 0.038],
            [c * 0.16, -0.66, s * 0.16, 0.003],
          ],
          bands: 5,
          ridge: 0.45,
          sides: 6,
          steps: 15,
        })
        body.close((body) =>
          body.spike({ at: [c * 0.51, -0.1, s * 0.51], to: [c * 0.2, -0.12, s * 0.2], r: 0.03, hook: 0, sides: 4 }),
        )
      },
      0.25,
    )
    body.tube({
      at: Array.from({ length: 13 }, (_, i) => [
        Math.cos((i / 12) * TURN) * 0.44,
        0.1,
        Math.sin((i / 12) * TURN) * 0.44,
        0.034,
      ]),
      sides: 5,
      steps: 13,
    })
    round(
      9,
      (c, s, i) =>
        i % 2
          ? body.close((body) => body.lamp({ at: [c * 0.47, 0.08, s * 0.47], r: 0.028 + (i % 3) * 0.008, sides: 6 }))
          : body.lamp({ at: [c * 0.47, 0.1, s * 0.47], r: 0.04 + (i % 3) * 0.008, sides: 6 }),
      0.2,
    )
    // The cap carries the bell.
    const [y, r, l, w] = [0.36, 0.33, 0.26, 0.04]
    round(
      7,
      (c, s) =>
        body.tube({
          at: [
            [c * r * 0.4, y + 0.08, s * r * 0.4, w],
            [c * r, y + 0.03, s * r, w * 1.9],
            [c * (r + l * 0.55), y - 0.1, s * (r + l * 0.55), w * 1.3],
            [c * (r + l), y - 0.1 + l * 0.1, s * (r + l), 0.003],
          ],
          flat: 1.7,
          bands: 3,
          ridge: 0.35,
          sides: 6,
          steps: 9,
        }),
      0.5,
    )
    body.tube({
      at: [
        [0, 0.52, 0, 0.15],
        [-0.02, 0.66, 0, 0.105],
        [-0.08, 0.88, 0, 0.055],
        [-0.26, 1.14, 0, 0.004],
      ],
      bands: 4,
      ridge: 0.55,
      sides: 8,
      steps: 12,
    })
    round(
      5,
      (c, s) =>
        body.tube({
          at: [
            [c * 0.06, 0.62, s * 0.06, 0.046],
            [c * 0.19 - 0.02, 0.79, s * 0.19, 0.034],
            [c * 0.38 - 0.06, 0.97, s * 0.38, 0.003],
          ],
          sides: 5,
          steps: 4,
          least: 1,
        }),
      0.3,
    ) // Thick at the foot, so that the crown is seen from afar too.
    body.sheet({
      nu: 8,
      nv: 52,
      at: (u, v) => {
        const a = v * TURN,
          k = Math.sin(u * Math.PI * 0.56),
          tear =
            u *
            u *
            (0.46 * Math.pow(Math.abs(Math.sin(a * 3.5 + 0.6)), 4) +
              0.14 * Math.pow(Math.abs(Math.sin(a * 8.5 + 2)), 5)),
          r = 0.74 * k * (1 + 0.07 * Math.cos(a * 8) * u)
        return [Math.cos(a) * r, 0.06 + 0.56 * Math.cos(u * Math.PI * 0.56) - 0.22 * u * u * u + tear, Math.sin(a) * r]
      },
      pulse: (u) => u * u,
      lag: (u) => u * 0.9,
      glow: (u, v) => 0.04 + 0.55 * Math.pow(u, 5) + 0.16 * Math.pow(0.5 + 0.5 * Math.cos(v * TURN * 8), 6) * u,
      thin: true,
      veins: 5,
    })
    /** @typedef {{ r: number, y: number, long: number, thick: number, lag: number, bands: number }} Thread */
    /** @param {number} c @param {number} s @param {Thread} of */
    const thread = (c, s, { r, y, long, thick, lag, bands }) =>
      body.feeler({
        at: [
          [c * r, y, s * r, thick],
          [c * r * 1.05, y - long * 0.35, s * r * 1.05, thick * 0.85],
          [c * r * 0.86, y - long * 0.7, s * r * 0.86, thick * 0.6],
          [c * r * 0.66, y - long, s * r * 0.66, 0.003],
        ],
        lag,
        bands,
        ridge: 0.6,
        steps: bands * 2,
      })
    round(
      7,
      (c, s, i) => {
        const one = () =>
          thread(c, s, { r: 0.44, y: 0.11, long: 1.25 + ((i * 0.37) % 1) * 0.75, thick: 0.034, lag: i * 0.7, bands: 8 })
        if (i === 3) body.close(one)
        else one()
      },
      0.5,
    )
    round(
      4,
      (c, s, i) => {
        const one = () =>
          thread(c, s, { r: 0.1, y: -0.2, long: 0.95 + ((i * 0.61) % 1) * 0.4, thick: 0.052, lag: i * 1.3, bands: 6 })
        if (i % 2) body.close(one)
        else one()
      },
      0.4,
    )
  },
}
