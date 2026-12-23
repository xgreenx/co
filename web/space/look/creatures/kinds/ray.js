// Long and calm: two fans of stiff blades on a spine of plates, thorns that grow towards the shoulders, two bent horns,
// a straight barbed tail.

import { eyes, jaw, plates } from '../parts.js'

/** @import { Kind } from '../herd.js' */

/** @type {Kind} */
export const ray = {
  kind: 'ray',
  sign: [
    [-0.72, 0, 0.22],
    [0.72, 0, 0.22],
  ],
  earth: 0.4,
  fine: 1.05,
  colours: [
    [0.007, 0.016, 0.036],
    [0.016, 0.03, 0.046],
    [0.26, 0.46, 0.78],
  ],
  size: 1.6,
  tempo: 0.24,
  wild: 0.8,
  grown: 0.014,
  build(body) {
    body.tube({
      at: [
        [0.98, -0.04, 0, 0.03],
        [0.88, -0.01, 0, 0.1],
        [0.7, 0.03, 0, 0.15],
        [0.52, 0.05, 0, 0.115],
        [0.3, 0.06, 0, 0.155],
        [0.02, 0.06, 0, 0.165],
        [-0.3, 0.03, 0, 0.12],
        [-0.58, 0.01, 0, 0.075],
      ],
      flat: 1.5,
      bands: 10,
      ridge: 0.3,
      sides: 9,
      steps: 30,
    })
    plates(
      body,
      [
        [0.92, 0.0, 0.11, 0.17, 0.26],
        [0.72, 0.05, 0.16, 0.24, 0.26],
        [0.5, 0.07, 0.16, 0.25, 0.26],
        [0.28, 0.09, 0.2, 0.32, 0.3],
        [0.04, 0.08, 0.2, 0.31, 0.3],
        [-0.2, 0.05, 0.165, 0.25, 0.28],
        [-0.42, 0.03, 0.12, 0.18, 0.24],
      ],
      { turn: 1.35, beak: 1.1, flare: 0.5, nv: 9 },
    )
    for (const [x, y, h] of [
      [0.6, 0.19, 0.14],
      [0.38, 0.25, 0.24],
      [0.14, 0.27, 0.34],
      [-0.1, 0.23, 0.28],
      [-0.32, 0.16, 0.2],
      [-0.52, 0.1, 0.14],
    ])
      body.spike({ at: [x, y - 0.06, 0], to: [-0.26, h, ((x * 31) % 1) * 0.06], r: 0.024 + h * 0.07, hook: 0.6 })
    body.tube({
      at: [
        [-0.52, 0.01, 0, 0.08],
        [-0.96, 0.05, 0, 0.064],
        [-1.4, 0.1, 0, 0.048],
        [-1.84, 0.17, 0, 0.034],
        [-2.3, 0.26, 0, 0.004],
      ],
      bands: 14,
      ridge: 0.8,
      sides: 6,
      steps: 28,
    })
    body.lamp({ at: [0.16, -0.09, 0], r: [0.3, 0.075, 0.12] })
    body.both((body) => {
      for (const [x, y, l] of [
        [-1.0, 0.055, 0.26],
        [-1.4, 0.1, 0.22],
        [-1.78, 0.16, 0.16],
      ])
        // Barbs to both sides, flat like a feather.
        body.close((body) => body.spike({ at: [x, y, 0.01], to: [-0.24, 0.02, l], r: 0.028, hook: 0.2 }))
      eyes(body, [
        [0.9, 0.035, 0.115, 0.03],
        [0.8, 0.07, 0.165, 0.024],
        [0.96, 0.0, 0.08, 0.019],
        [0.86, -0.015, 0.15, 0.017],
        [0.72, 0.06, 0.205, 0.015],
      ])
      jaw(body, [0.92, -0.08, 0.05], 0.34, 0.04, 2)
      body.tube({
        at: [
          [0.74, 0.05, 0.18, 0.05],
          [1.0, 0.13, 0.4, 0.04],
          [1.34, 0.16, 0.44, 0.026],
          [1.66, 0.06, 0.26, 0.002],
        ],
        bands: 8,
        ridge: 0.5,
        sides: 6,
        steps: 16,
      }) // The horns bend towards each other.
      // The fan: the first blade the longest and on top, each next one lower and further back.
      for (let i = 0; i < 7; i++) {
        const a = -0.3 + i * 0.235,
          l = 1.72 - i * 0.135,
          [c, s] = [Math.cos(a), Math.sin(a)],
          y = 0.1 - i * 0.014,
          w = 0.03 - i * 0.0015
        /** @param {number} f @param {number} r */
        const on = (f, r) => [0.16 - i * 0.035 - s * l * f, y + 0.1 * Math.sin(f * 2.6), 0.1 + c * l * f, r]
        if (i % 2)
          body.close((body) =>
            body.blade({
              root: [0.1, 0.06, 0.14],
              at: [on(0, w * 0.7), on(0.3, w * 1.1), on(0.62, w * 1.25), on(0.86, w * 0.8), on(1, 0.003)],
              lag: i * 0.16,
            }),
          )
        else
          body.blade({
            root: [0.1, 0.06, 0.14],
            at: [on(0, w * 0.7), on(0.3, w * 1.1), on(0.62, w * 1.25), on(0.86, w * 0.8), on(1, 0.003)],
            lag: i * 0.16,
          })
      }
      for (const [x, z, r] of [
        [0.42, 0.165, 0.04],
        [0.18, 0.195, 0.05],
        [-0.08, 0.175, 0.044],
      ])
        body.lamp({ at: [x, -0.01, z], r: [r * 1.5, r * 0.8, r], sides: 7 })
      for (const [x, l, lag] of [
        [0.62, 0.8, 0.3],
        [0.44, 0.7, 1.5],
        [0.24, 0.6, 2.6],
      ])
        body.close((body) =>
          body.feeler({
            at: [
              [x, -0.06, 0.1, 0.034],
              [x + 0.12, -0.24 * l, 0.2, 0.026],
              [x + 0.02, -0.52 * l, 0.22, 0.016],
              [x - 0.16, -0.74 * l, 0.14, 0.002],
            ],
            lag,
            bands: 3,
            ridge: 0.4,
            steps: 9,
          }),
        )
    })
  },
}
