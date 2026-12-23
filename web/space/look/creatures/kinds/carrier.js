// Heavy: a long low barge with a flat back, a row of tall chimneys with fire inside, hard pods along both flanks
// between ribs, short broad paddles.

import { eyes, jaw } from '../parts.js'

/** @import { Kind } from '../herd.js' */

/** @type {Kind} */
export const carrier = {
  kind: 'carrier',
  sign: [
    [-0.45, 0.38, 0.24],
    [0.45, 0.38, 0.24],
    [-0.45, -0.38, 0.24],
    [0.45, -0.38, 0.24],
  ],
  earth: 0.7,
  fine: 1.0,
  colours: [
    [0.012, 0.022, 0.009],
    [0.034, 0.034, 0.01],
    [0.52, 0.58, 0.26],
  ],
  size: 1.7,
  tempo: 0.2,
  wild: 0.6,
  grown: 0.018,
  build(body) {
    body.tube({
      at: [
        [1.52, 0.0, 0, 0.05],
        [1.42, 0.0, 0, 0.13],
        [1.2, 0.0, 0, 0.18],
        [0.7, 0.0, 0, 0.205],
        [0.1, 0.0, 0, 0.21],
        [-0.5, 0.0, 0, 0.205],
        [-1.02, 0.0, 0, 0.18],
        [-1.34, 0.01, 0, 0.12],
        [-1.5, 0.02, 0, 0.05],
      ],
      flat: 2.0,
      bands: 12,
      ridge: 0.12,
      sides: 10,
      steps: 36,
    })
    for (const [x, w, l] of [
      [1.36, 0.27, 0.42],
      [1.02, 0.39, 0.46],
      [0.62, 0.44, 0.48],
      [0.2, 0.45, 0.48],
      [-0.22, 0.45, 0.48],
      [-0.64, 0.43, 0.46],
    ])
      body.plate({ at: [x, 0.02], r: [0.21, w], long: l, turn: 1.0, beak: 0.15, flare: 0.2, nv: 8, nu: 2 })
    // The last one bends down over the tail and ends in a point.
    body.plate({ at: [-1.02, 0.02], r: [0.21, 0.37], long: 0.38, turn: 1.0, beak: 0.9, flare: -0.42, nv: 8 })
    for (const [x, z, h, r] of [
      [0.86, 0, 0.52, 0.105],
      [0.36, 0.03, 0.74, 0.13],
      [-0.16, -0.03, 0.84, 0.14],
      [-0.66, 0.02, 0.66, 0.12],
      [-1.08, 0, 0.42, 0.09],
    ]) {
      // Chimneys, each with its fire inside.
      body.tube({
        at: [
          [x + 0.02, 0.12, z, r * 1.5],
          [x - 0.01, 0.2 + h * 0.35, z * 1.6, r * 0.92],
          [x - 0.06, 0.2 + h * 0.75, z * 2.4, r * 0.8],
          [x - 0.12, 0.2 + h, z * 3, r * 1.18],
        ],
        bands: 4,
        ridge: 0.55,
        sides: 7,
        steps: 8,
      })
      body.lamp({ at: [x - 0.105, 0.165 + h, z * 2.9], r: [r * 0.95, r * 0.95, r * 0.95], sides: 8 })
      body.close((body) => {
        for (let i = 0; i < 4; i++) {
          const a = (i * Math.PI) / 2 + 0.6
          body.spike({
            at: [x - 0.11 + Math.cos(a) * r * 0.9, 0.16 + h, z * 3 + Math.sin(a) * r * 0.9],
            to: [Math.cos(a) * r * 0.9 - 0.02, r * 1.5, Math.sin(a) * r * 0.9],
            r: r * 0.26,
            hook: -0.2,
            sides: 4,
          })
        }
      })
    }
    body.spike({ at: [1.46, 0.01, 0], to: [0.4, 0.06, 0], r: 0.07, hook: 0 }) // The bow.
    body.close((body) =>
      body.tube({
        at: [
          [-1.42, 0.01, 0, 0.08],
          [-1.66, 0.03, 0, 0.06],
          [-1.94, 0.1, 0, 0.004],
        ],
        bands: 5,
        ridge: 0.6,
        sides: 6,
        steps: 10,
      }),
    )
    body.both((body) => {
      eyes(body, [
        [1.36, 0.09, 0.15, 0.044],
        [1.27, 0.1, 0.22, 0.036],
        [1.44, 0.06, 0.1, 0.028],
        [1.32, 0.0, 0.25, 0.025],
        [1.41, -0.02, 0.19, 0.021],
        [1.2, 0.04, 0.31, 0.019],
      ])
      jaw(body, [1.4, -0.08, 0.09], 0.36, 0.048, 2)
      for (const [i, x] of [0.98, 0.62, 0.26, -0.1, -0.46, -0.82].entries()) {
        const r = 0.125 - Math.abs(i - 2.3) * 0.01,
          z = 0.4 - Math.abs(i - 2.5) * 0.022
        const pod = () =>
          body.tube({
            at: [
              [x + 0.16, 0.03, z, 0.02],
              [x + 0.1, 0.03, z + 0.03, r * 0.85],
              [x, 0.03, z + 0.04, r],
              [x - 0.1, 0.03, z + 0.03, r * 0.8],
              [x - 0.17, 0.03, z, 0.02],
            ],
            bands: 2,
            ridge: 0.2,
            sides: 6,
            steps: 6,
          }) // A closed pod, lying along the flank.
        if (i === 5) body.close(pod)
        else pod()
        const rib = () =>
          body.tube({
            at: [
              [x - 0.16, 0.1, z - 0.22, 0.018],
              [x - 0.19, 0.14, z + 0.06, 0.04],
              [x - 0.19, -0.02, z + 0.19, 0.034],
              [x - 0.2, -0.17, z + 0.06, 0.004],
            ],
            bands: 3,
            ridge: 0.35,
            sides: 5,
            steps: 6,
          })
        if (i % 2) body.close(rib)
        else rib()
        body.close((body) =>
          body.lamp({ at: [x + 0.02, 0.05, z + 0.04 + r * 0.92], r: [r * 0.42, r * 0.22, r * 0.2], sides: 6 }),
        )
      }
      for (const [x, z, l] of [
        [1.1, 0.33, 0.24],
        [-1.12, 0.3, 0.28],
      ])
        body.close((body) => body.spike({ at: [x, 0.02, z - 0.06], to: [-0.24, 0.02, l], r: 0.055, hook: 0.25 }))
      for (const [x, l, lag] of [
        [0.8, 0.62, 0],
        [0.08, 0.72, 0.7],
        [-0.64, 0.62, 1.4],
      ])
        body.blade({
          root: [x, -0.04, 0.34],
          at: [
            [x, -0.05, 0.3, 0.04],
            [x - 0.06, -0.07, 0.3 + l * 0.45, 0.036],
            [x - 0.2, -0.08, 0.3 + l * 0.85, 0.03],
            [x - 0.36, -0.07, 0.3 + l, 0.004],
          ],
          lag,
          flat: 4.5,
          bands: 3,
        })
      for (const [z, l, lag] of [
        [0.1, 0.5, 0.6],
        [0.2, 0.4, 1.7],
      ])
        body.close((body) =>
          body.feeler({
            at: [
              [1.38, -0.1, z, 0.034],
              [1.26, -0.2, z * 1.4, 0.028],
              [1.26 - l * 0.5, -0.25, z * 1.6, 0.018],
              [1.26 - l, -0.24, z * 1.5, 0.003],
            ],
            lag,
            bands: 3,
            ridge: 0.4,
            steps: 9,
          }),
        ) // A short beard, swept back.
    })
  },
}
