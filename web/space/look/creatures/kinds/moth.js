// Tiny and restless: a swollen body full of light, four long clear wings out of step, combs for feelers and hooked
// legs.

/** @import { Kind } from '../herd.js' */

/** @type {Kind} */
export const moth = {
  kind: 'moth',
  sign: [[0, 0, 0.2]],
  earth: 0.5,
  fine: 1.05,
  colours: [
    [0.05, 0.026, 0.004],
    [0.098, 0.056, 0.01],
    [0.95, 0.7, 0.28],
  ],
  skin: 'CLEAR_WINGS',
  size: 0.62,
  tempo: 1.7,
  stir: 2.2,
  wild: 1.3,
  grown: 0.016,
  build(body) {
    body.tube({
      at: [
        [0.62, 0.04, 0, 0.05],
        [0.54, 0.07, 0, 0.14],
        [0.4, 0.08, 0, 0.155],
        [0.28, 0.1, 0, 0.115],
        [0.12, 0.13, 0, 0.215],
        [-0.08, 0.11, 0, 0.205],
        [-0.24, 0.04, 0, 0.11],
        [-0.44, -0.04, 0, 0.06],
        [-0.72, -0.09, 0, 0.1],
        [-0.88, -0.07, 0, 0.075],
        [-1.04, 0, 0, 0.035],
        [-1.18, 0.12, 0, 0.002],
      ],
      flat: 1.12,
      bands: 12,
      ridge: 0.32,
      sides: 9,
      steps: 36,
    })
    body.lamp({ at: [-0.42, -0.125, 0], r: [0.27, 0.19, 0.19], sides: 13 })
    for (const [x, y, ry, rz, long] of [
      [0.58, 0.09, 0.13, 0.16, 0.2],
      [0.26, 0.16, 0.19, 0.23, 0.24],
      [0.08, 0.16, 0.22, 0.26, 0.26],
      [-0.12, 0.11, 0.16, 0.19, 0.2],
    ])
      body.plate({ at: [x, y], r: [ry, rz], long, turn: 1.4, beak: 1, flare: 0.42 })
    // The light hangs in the rear like a drop, held by rings of shell.
    for (const [x, y, ry, rz, long, tilt] of [
      [-0.2, -0.01, 0.19, 0.19, 0.13],
      [-0.36, -0.06, 0.235, 0.235, 0.12],
      [-0.52, -0.08, 0.25, 0.25, 0.12],
      [-0.67, -0.09, 0.215, 0.215, 0.12],
      [-0.79, -0.09, 0.16, 0.16, 0.12],
    ])
      body.plate({ at: [x, y], r: [ry, rz], long, turn: 2.0, beak: 0.7, flare: 0.07, nv: 12 })
    for (const [x, y, h] of [
      [0.22, 0.34, 0.2],
      [0.04, 0.36, 0.26],
      [-0.14, 0.26, 0.18],
    ])
      body.spike({ at: [x, y - 0.03, 0], to: [-0.16, h, ((x * 53) % 1) * 0.08], r: 0.034, hook: 0.5 })
    body.both((body) => {
      body.lamp({ at: [0.55, 0.12, 0.115], r: [0.066, 0.074, 0.06], sides: 8 })
      body.lamp({ at: [0.45, 0.19, 0.105], r: 0.036, sides: 6 })
      body.close((body) => {
        body.lamp({ at: [0.61, 0.02, 0.085], r: 0.024, sides: 5 })
        body.lamp({ at: [0.44, 0.05, 0.15], r: 0.026, sides: 5 })
      })
      body.tube({
        at: [
          [0.58, -0.02, 0.05, 0.04],
          [0.74, -0.1, 0.1, 0.034],
          [0.86, -0.22, 0.07, 0.018],
          [0.84, -0.32, 0.02, 0.002],
        ],
        sides: 5,
        steps: 7,
      })
      // Slits in the shell of the rear, the light shows through.
      for (const x of [-0.36, -0.52, -0.67]) body.lamp({ at: [x, -0.06, 0.25], r: [0.02, 0.105, 0.03], sides: 6 })
      // A comb on each side of the brow.
      const comb = [
        [0.54, 0.19, 0.06, 0.032],
        [0.74, 0.4, 0.18, 0.024],
        [0.98, 0.5, 0.36, 0.016],
        [1.18, 0.46, 0.54, 0.003],
      ]
      body.tube({ at: comb, sides: 5, steps: 8 })
      for (const [i, l] of [0.1, 0.15, 0.17, 0.15, 0.1].entries()) {
        const t = (i + 1) / 6,
          k = Math.min(2, Math.floor(t * 3)),
          f = t * 3 - k,
          p = comb[k].map((v, n) => v + (comb[k + 1][n] - v) * f)
        body.close((body) =>
          body.tube({
            at: [
              [p[0], p[1], p[2], 0.014],
              [p[0] + l * 0.6, p[1] - l * 0.3, p[2] - l * 0.4, 0.01],
              [p[0] + l * 1.2, p[1] - l * 0.2, p[2] - l * 0.5, 0.002],
            ],
            sides: 4,
            steps: 4,
          }),
        )
      }
      body.wing({
        root: [0.14, 0.26, 0.13],
        lead: [
          [0.22, 0.26, 0.12],
          [0.46, 0.31, 0.46],
          [0.62, 0.35, 0.92],
          [0.62, 0.38, 1.32],
          [0.48, 0.39, 1.52],
          [0.28, 0.39, 1.6],
        ],
        trail: [
          [0.02, 0.24, 0.12],
          [-0.03, 0.28, 0.46],
          [-0.08, 0.32, 0.92],
          [-0.08, 0.35, 1.3],
          [0.04, 0.38, 1.5],
          [0.24, 0.39, 1.6],
        ],
        ribs: 7,
        steps: 30,
        across: 4,
        net: true,
        notch: 0,
      })
      body.wing({
        root: [-0.06, 0.2, 0.13],
        lead: [
          [0, 0.2, 0.12],
          [-0.08, 0.23, 0.44],
          [-0.18, 0.25, 0.82],
          [-0.3, 0.26, 1.12],
          [-0.46, 0.26, 1.28],
          [-0.64, 0.26, 1.33],
        ],
        trail: [
          [-0.18, 0.16, 0.09],
          [-0.46, 0.17, 0.38],
          [-0.74, 0.19, 0.74],
          [-0.9, 0.22, 1.04],
          [-0.86, 0.25, 1.24],
          [-0.68, 0.26, 1.33],
        ],
        ribs: 6,
        lag: 1.2,
        steps: 26,
        across: 4,
        net: true,
        notch: 0,
      })
      for (const [x, l, lag] of [
        [0.3, 0.8, 0.2],
        [0.12, 0.95, 1.1],
        [-0.06, 0.85, 2.0],
      ])
        body.feeler({
          at: [
            [x, 0.02, 0.12, 0.044],
            [x + 0.14 * l, -0.12, 0.4 * l, 0.036],
            [x + 0.1 * l, -0.44 * l, 0.42 * l, 0.026],
            [x - 0.12 * l, -0.6 * l, 0.26 * l, 0.002],
          ],
          lag,
          bands: 3,
          ridge: 0.45,
          steps: 9,
        })
    })
  },
}
