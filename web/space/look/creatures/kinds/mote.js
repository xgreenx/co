// The small ones that circle a large one: a body, two wings and a lamp.

/** @import { Kind } from '../herd.js' */

/** @type {Kind} */
export const mote = {
  kind: 'mote',
  size: 0.15,
  fine: 1.3,
  tempo: 1.3,
  wild: 0.7,
  grown: 0.012,
  earth: 0,
  build(body) {
    body.tube({
      at: [
        [0.9, 0, 0, 0.03],
        [0.55, 0.04, 0, 0.26],
        [0.05, 0.05, 0, 0.3],
        [-0.45, 0, 0, 0.16],
        [-1.1, 0.1, 0, 0.02],
      ],
      bands: 4,
      sides: 8,
      steps: 16,
    })
    body.lamp({ at: [0, -0.16, 0], r: 0.22 })
    body.both((body) =>
      body.wing({
        root: [0.2, 0.2, 0.14],
        lead: [
          [0.3, 0.2, 0.12],
          [0.4, 0.3, 0.7],
          [0, 0.3, 1.4],
        ],
        trail: [
          [-0.2, 0.15, 0.12],
          [-0.35, 0.2, 0.7],
          [-0.05, 0.3, 1.38],
        ],
        ribs: 2,
        steps: 10,
        across: 4,
      }),
    )
  },
}
