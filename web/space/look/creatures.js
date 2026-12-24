// The members as living creatures, of the kind that the company gives its role; round a large one circle a few small ones.

import { Vector3 } from '../../three/three.js'
import { MEMBER } from '../look.js'
import { herd } from './creatures/herd.js'
import { bell } from './creatures/kinds/bell.js'
import { carrier } from './creatures/kinds/carrier.js'
import { crown } from './creatures/kinds/crown.js'
import { dart } from './creatures/kinds/dart.js'
import { eye } from './creatures/kinds/eye.js'
import { lantern } from './creatures/kinds/lantern.js'
import { mote } from './creatures/kinds/mote.js'
import { moth } from './creatures/kinds/moth.js'
import { needle } from './creatures/kinds/needle.js'
import { ray } from './creatures/kinds/ray.js'
import { shell } from './creatures/kinds/shell.js'
import { sting } from './creatures/kinds/sting.js'

/** @import { Drawn, Flock } from '../look.js' */
/** @import { Creature } from './creatures/herd.js' */

const KINDS = [dart, shell, sting, eye, crown, ray, carrier, needle, bell, lantern, moth, mote]
/** By kind, how large: a large kind is a little larger than a small one, not three times. @type {Map<string, number>} */
const KNOWN = new Map(KINDS.map(({ kind, size }) => [kind, MEMBER * size ** -0.65]))
/** The kind of a member whose role has none, or one that is not here. */
const ANY = 'moth'
const MOST = 256
/** So many small ones circle a large one. */
const COMPANY = 5
/** Which kinds have company: how far out it circles, in the large one's own size, and how large a small one is. */
const LARGE = new Map([
  ['shell', { far: 2.1, size: 1 }],
  ['crown', { far: 3.2, size: 0.5 }],
])
/** From this half length of a large one on the screen its small ones are drawn, px. */
const SEEN = 34
/** How fast the small ones circle, radians a second. */
const ROUND = 0.45

/** @returns {Flock} */
export function creatures() {
  const all = herd(KINDS, MOST)
  let last = 0
  return {
    object: all.object,
    async paint() {
      // One kind a turn, so that the page answers in between.
      while (all.build()) await new Promise((next) => setTimeout(next))
    },
    frame(fliers, eye, height, seconds) {
      const dt = Math.min(0.1, Math.max(0, seconds - last))
      last = seconds
      const drawn = fliers.map(creature)
      const zoom = (height / 2) * eye.projectionMatrix.elements[5]
      /** @param {Creature} one */
      const near = ({ at, size }) => size * zoom >= SEEN * eye.position.distanceTo(new Vector3(at.x, at.y, at.z))
      return all
        .frame([...drawn, ...drawn.filter(near).flatMap((one) => company(one, seconds))], eye, height, dt)
        .slice(0, drawn.length)
    },
    close: all.close,
  }
}

/** @param {Drawn} flier @returns {Creature} */
const creature = ({ name, kind = ANY, state, at, to, swell, share = 1 }) => {
  const its = KNOWN.has(kind) ? kind : ANY
  return { name, kind: its, state, at, to, swell, size: (KNOWN.get(its) ?? MEMBER) * share }
}

/** The small ones round a large one. @param {Creature} large @param {number} seconds @returns {Creature[]} */
function company({ name, kind, state, at, size }, seconds) {
  const its = LARGE.get(kind)
  if (!its) return []
  return Array.from({ length: COMPANY }, (_, i) => {
    const turn = seconds * ROUND * (1 + (i % 3) * 0.22) + i * 2.4
    const far = size * (its.far + (i % 3) * 0.29)
    const [c, s] = [Math.cos(turn), Math.sin(turn)]
    const wave = turn * 0.7 + i
    return {
      name: `${name}/${i}`,
      kind: 'mote',
      state,
      at: { x: at.x + c * far, y: at.y + size * (0.65 + 0.35 * Math.sin(wave)), z: at.z - s * far * 0.8 },
      to: { x: -s, y: 0.1 * Math.cos(wave), z: -c * 0.8 },
      size: size * its.size,
    }
  })
}
