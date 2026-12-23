// Builds one body out of flesh, plates, thorns, wings, feelers and lamps. Its nose points to x = 1, up is y, the wings
// lie
// along z. Each part comes down to the skin of what was built before it, so none floats.

import { Carrier } from './carrier.js'
import { along, between, cross, dot, less, middle, unit } from './line.js'

/** What a point is made of; the shader moves and colours it by this number. */
export const TISSUE = { flesh: 0, wing: 1, feeler: 2, lamp: 3, sheet: 4, veil: 5 }
const STILL = [0, 0, 0, 0]
/** How far under the skin a root sits. */
const SINK = 0.008
/** Where a bone takes its places from the edge it follows: in even steps, or it bends apart from its skin. */
const EVEN = Array.from({ length: 9 }, (_, i) => i / 8)
/** The numbers each point has. */
const SIZES = { position: 3, normal: 3, root: 3, tissue: 4, skin: 2, limb: 4 }

/** @typedef {'plate' | 'spike' | 'trunk' | 'tube' | 'feeler' | 'lamp' | 'wing' | 'sheet'} What */
/**
 * @typedef {object} Part
 * @property {What} what
 * @property {number} side 1, or -1 for the left one of two
 * @property {number} from its first point
 * @property {number} to the point after its last
 * @property {number[]} root the points that sit in the skin
 * @property {number[][]} rows its points, row by row; none where nothing can hang on it
 * @property {boolean} hollow whether the rows are rings round an inside
 * @property {boolean} winged made of what wings are made of
 * @property {boolean} stay it stands where it was put
 * @property {number | undefined} halo for a lamp
 * @property {Carrier | undefined} carrier
 */
/** @typedef {number | ((u: number, v: number) => number)} Across a number, or one for each place on a surface */

export class Body {
  /** @type {{ [K in keyof typeof SIZES]: number[] }} */
  list = { position: [], normal: [], root: [], tissue: [], skin: [], limb: [] }
  /** @type {{ flesh: number[], lamps: number[], wings: number[] }} the triangles, in the order they are drawn */
  faces = { flesh: [], lamps: [], wings: [] }
  /** Each lamp's place and its size. @type {number[][]} */
  halos = []
  /** @type {Part[]} */
  parts = []
  side = 1
  /** @type {Part | null} */
  #open = null

  /**
   * @param {number} fine the share of the detail that its kind asks for
   * @param {number} grown how far points are pushed aside, so that it looks grown and not made
   */
  constructor(fine, grown) {
    this.fine = fine
    this.grown = grown
    this.light = fine < 0.5
  }

  get points() {
    return this.list.position.length / 3
  }

  /** `n` pieces at full detail, never under `least`. @param {number} n @param {number} least */
  cut(n, least) {
    return Math.max(least, Math.round(n * this.fine))
  }

  /** Small parts that only the full body has. @param {(body: Body) => void} make */
  close(make) {
    if (!this.light) make(this)
  }

  /** Draws what `make` draws on both sides. @param {(body: Body) => void} make */
  both(make) {
    make(this)
    this.side = -1
    make(this)
    this.side = 1
  }

  /**
   * A curved plate over the back.
   * @param {object} of
   * @param {number[]} of.at
   * @param {number[]} of.r half its height and half its width
   * @param {number} of.long
   * @param {number} [of.turn] half its arc
   * @param {number} [of.flare] how far its rear edge opens
   * @param {number} [of.beak] how far the middle of that edge goes on
   * @param {number} [of.tilt]
   * @param {number} [of.nu]
   * @param {number} [of.nv]
   */
  plate({ at: [x, y, z = 0], r: [ry, rz], long, turn = 1.9, flare = 0.22, beak = 0.5, tilt = 0, nu = 3, nv = 10 }) {
    /** @param {number} u @param {number} a */
    const on = (u, a) => {
      const wide = 1 + flare * u * u
      const top = Math.max(0, Math.cos(a - tilt))
      return [
        x - long * u * (1 + beak * top ** 5),
        y + Math.cos(a) * ry * wide + 0.12 * ry * Math.sin(u * Math.PI),
        z + Math.sin(a) * rz * wide,
      ]
    }
    const e = 1e-3
    this.#part('plate', (part) => {
      const steps = this.cut(nu, 2)
      const across = this.cut(nv, 3)
      part.rows = grid(steps, across, (u, v) => {
        const a = (v * 2 - 1) * turn
        let n = unit(cross(less(on(u + e, a), on(u - e, a)), less(on(u, a + e), on(u, a - e))))
        if (n[1] * Math.cos(a) * ry + n[2] * Math.sin(a) * rz < 0) n = n.map((c) => -c)
        return this.#point(on(u, a), n, [x, y, z], [TISSUE.flesh, u, 0], [a / 6.28318 + 1, 1.22 + 0.74 * u])
      })
      part.root = part.rows[0]
      this.#net(part.rows, this.faces.flesh, true)
    })
  }

  /**
   * A thorn from `at` along `to`, bent towards the rear by `hook`.
   * @param {{ at: number[], to: number[], r: number, hook?: number, sides?: number }} of
   */
  spike({ at: [x, y, z], to: [dx, dy, dz], r, hook = 0.3, sides = 5 }) {
    const bent = hook * Math.hypot(dx, dy, dz)
    const tip = [x + dx - bent * 0.5, y + dy, z + dz, 0.002]
    if (this.light) return this.tube({ what: 'spike', at: [[x, y, z, r], tip], sides, steps: 1, least: 1 })
    const at = [
      [x, y, z, r * 0.25],
      [x + dx * 0.2 + bent * 0.06, y + dy * 0.22, z + dz * 0.22, r],
      [x + dx * 0.5 + bent * 0.12, y + dy * 0.58, z + dz * 0.58, r * 0.62],
      tip,
    ]
    this.tube({ what: 'spike', at, sides, steps: 5, least: 1 })
  }

  /** @param {Omit<Parameters<Body['tube']>[0], 'kind' | 'what'>} of */
  feeler(of) {
    this.tube({ sides: 5, ...of, kind: TISSUE.feeler })
  }

  /**
   * A tube along a line; each point of it is a place and a radius.
   * @param {object} of
   * @param {number[][]} of.at
   * @param {number} [of.flat] how much wider than high
   * @param {number} [of.bands] rings of shell
   * @param {number} [of.ridge] how far a ring stands out
   * @param {number} [of.sides]
   * @param {number} [of.steps]
   * @param {number} [of.kind]
   * @param {number} [of.lag] how much later it moves
   * @param {number} [of.least] steps it keeps in a light body
   * @param {What} [of.what]
   * @param {boolean} [of.end] its root is its end
   */
  tube(of) {
    const { at, flat = 1, ridge = 0.16, kind = TISSUE.flesh, lag = 0, end = false } = of
    const least = of.least ?? 5
    const bands = this.light && kind === TISSUE.feeler ? 0 : (of.bands ?? 0)
    const what = of.what ?? (kind === TISSUE.feeler ? 'feeler' : of.bands ? 'trunk' : 'tube')
    this.#part(what, (part) => {
      const sides = this.cut(of.sides ?? 10, bands ? (this.light ? 4 : 7) : 3)
      const wanted = of.steps ?? at.length * 4
      const steps = bands
        ? bands * this.cut(wanted / bands, this.light ? 1 : 2)
        : this.cut(wanted, this.light ? Math.min(3, least) : least)
      /** Its radius at `t`, with its rings. @param {number} t */
      const thick = (t) => {
        const f = (bands * t + 0.8) % 1
        return along(at, t)[3] * (bands ? 1 + ridge * (f < 0.8 ? 1 - f / 0.8 : f * 5 - 4) : 1)
      }
      let side = [0, 0, 1]
      const rings = Array.from({ length: steps + 1 }, (_, i) => {
        const t = i / steps
        const p = along(at, t)
        const [before, after] = [Math.max(0, t - 0.01), Math.min(1, t + 0.01)]
        const step = less(along(at, after), along(at, before))
        const way = unit(step)
        const up = unit(cross(side, way))
        side = unit(cross(way, up))
        const r = Math.max(thick(t), 0.002)
        const slope = (thick(after) - thick(before)) / Math.max(1e-4, Math.hypot(...step))
        return Array.from({ length: sides + 1 }, (_, k) => {
          const a = (k / sides) * Math.PI * 2
          const [c, s] = [Math.cos(a), Math.sin(a)]
          const n = unit(up.map((v, j) => v * c + (side[j] * s) / flat))
          const place = up.map((v, j) => p[j] + (v * c + side[j] * s * flat) * r)
          return this.#point(
            place,
            unit(n.map((v, j) => v - way[j] * slope)),
            at[0],
            [kind, t, lag],
            [k / sides, bands * t],
          )
        })
      })
      this.#net(rings, this.faces.flesh, true)
      const flesh = kind === TISSUE.flesh && what !== 'spike'
      const foot = rings[end ? steps : 0]
      if (flesh && !this.light) this.#cap(foot)
      // A thorn sits in the skin up to its widest ring.
      part.root ||= what === 'spike' && steps > 1 ? rings[1] : foot
      part.winged = part.what === what && kind === TISSUE.wing
      if (flesh) [part.rows, part.hollow] = [rings, true]
    })
  }

  /**
   * A light, soft towards its edge.
   * @param {{ at: number[], r: number | number[], sides?: number }} of
   */
  lamp({ at, r, sides = 12 }) {
    const R = Array.isArray(r) ? r : [r, r, r]
    this.#part('lamp', (part) => {
      const rows = grid(this.cut(sides * 0.7, this.light ? 3 : 4), this.cut(sides, this.light ? 4 : 5), (u, v) => {
        const [a, b] = [u * Math.PI, v * Math.PI * 2]
        const n = [Math.cos(a), Math.sin(a) * Math.cos(b), Math.sin(a) * Math.sin(b)]
        return this.#point(
          n.map((c, k) => at[k] + c * R[k]),
          unit(n.map((c, k) => c / R[k])),
          at,
          [TISSUE.lamp, u, 0],
          [v, 0],
        )
      })
      const last = rows.length - 2
      for (let i = 0; i <= last; i++)
        for (let k = 0; k + 1 < rows[i].length; k++) {
          const [a, b, c, d] = [rows[i][k], rows[i][k + 1], rows[i + 1][k], rows[i + 1][k + 1]]
          if (i) this.#face(a, b, c, this.faces.lamps)
          if (i < last) this.#face(b, d, c, this.faces.lamps)
        }
      const [x, y, z] = this.#uneven(at)
      part.halo = this.halos.push([x, y, z * this.side, Math.cbrt(R[0] * R[1] * R[2])]) - 1
    })
  }

  /**
   * A membrane between two edges, each from the root to the tip. Its rear edge hangs between the ribs.
   * @param {object} of
   * @param {number[]} of.root
   * @param {number[][]} of.lead
   * @param {number[][]} of.trail
   * @param {number} [of.ribs]
   * @param {number} [of.lag]
   * @param {number} [of.steps]
   * @param {number} [of.across]
   * @param {number} [of.torn]
   * @param {boolean} [of.net] an insect's wing: a net of fine threads
   * @param {number} [of.notch] how deep the bites in a net's rear edge go
   */
  wing({ root, lead, trail, ribs = 4, lag = 0, steps = 22, across = 7, torn = 0, net = false, notch = 1 }) {
    /** Where the rear edge ends, as a share of the way to `trail`. @param {number} t */
    const hang = (t) => {
      const rib = Math.abs(Math.sin(t * ribs * Math.PI))
      if (net)
        return (
          1 - notch * (0.2 * Math.abs(Math.sin(t * 7.3 + 1)) ** 24 + 0.16 * Math.abs(Math.sin(t * 4.1 + 2.2)) ** 40)
        )
      const tear = torn * (0.35 + 0.65 * ((Math.floor(t * ribs) * 0.618 + 0.3) % 1))
      return (
        1 +
        torn * 0.1 * Math.abs(Math.cos(t * ribs * Math.PI)) ** 8 -
        (0.16 + tear * 0.42) * rib ** (1 - 0.4 * torn) * Math.min(1, t * 3)
      )
    }
    this.#part('wing', (part) => {
      const limb = net ? [1, 1, 0, 0] : STILL
      part.rows = grid(this.cut(steps, 8), this.cut(across, 2), (t, u) => {
        const p = between(along(lead, t), along(trail, t), u * hang(t))
        p[1] += Math.sin(u * Math.PI) * 0.05 * (1 - t * 0.5)
        return this.#point(p, [0, 1, 0], root, [TISSUE.wing, t, lag], [u, t * ribs], limb)
      })
      part.root = part.rows[0]
      this.#net(part.rows, this.faces.wings, false)
      this.#bone(root, lead, 0.032, 0.008, { sides: 5, steps: 10, lag }, net)
    })
  }

  /**
   * A fin: straight rays fan out from the root, and its skin ends between them in soft tatters.
   * @param {object} of
   * @param {number[]} of.root
   * @param {number[][]} of.lead the first ray
   * @param {number[][]} of.trail the last ray
   * @param {number} of.rays
   * @param {number} of.steps
   * @param {number} [of.lag]
   */
  fin({ root, lead, trail, rays, steps, lag = 0 }) {
    /** @param {number} u */
    const long = (u) => {
      const f = u * rays
      const gap = Math.abs(f - Math.round(f)) * 2
      return 1 - 0.1 * Math.abs(Math.sin(u * 2.7 + 1)) - 0.17 * gap ** 0.7 - 0.05 * gap * Math.sin(u * 41)
    }
    this.#part('wing', (part) => {
      part.rows = grid(this.cut(steps, 3), rays * this.cut(2, 1), (t, u) => {
        const l = t * long(u)
        const p = between(along(lead, l), along(trail, l), u)
        p[1] += 0.05 * t * Math.sin(u * rays * Math.PI * 2)
        return this.#point(p, [0, 1, 0], root, [TISSUE.wing, t, lag], [t * 0.92, u * rays])
      })
      part.root = part.rows[0]
      this.#net(part.rows, this.faces.wings, false)
      this.#bone(root, lead, 0.03, 0.006, { sides: 4, steps: 6, lag }, false)
    })
  }

  /**
   * A stiff blade that turns as a wing does; several on one root slide over one another like a fan.
   * @param {{ root: number[], at: number[][], lag?: number, flat?: number, bands?: number }} of
   */
  blade({ root, at, lag = 0, flat = 6, bands = 5 }) {
    const from = this.points
    this.tube({ at, flat, bands, ridge: 0.1, sides: 6, steps: bands * 2, kind: TISSUE.wing, lag })
    this.#turn(from, root, (skin) => -1 - skin)
  }

  /**
   * A wing with thorns on its front edge, each `[t, length]`. They turn with it.
   * @param {Parameters<Body['wing']>[0]} wing
   * @param {number[][]} thorns
   * @param {number} r
   */
  armed(wing, thorns, r) {
    this.wing(wing)
    const { list } = this
    const own = this.parts[this.parts.length - 1]
    const bone = own.from + own.rows.length * own.rows[0].length
    const n = wing.lead.length - 1
    for (const [t, l] of thorns)
      this.close(() => {
        const i = Math.min(n - 1, Math.floor(t * n))
        const [x, y, z] = between(wing.lead[i], wing.lead[i + 1], t * n - i)
        const from = this.points
        const at = [
          [x, y, z, r * 0.25],
          [x + l * 0.2, y + l * 0.04, z + l * 0.08, r],
          [x + l * 0.55, y + l * 0.1, z + l * 0.3, r * 0.6],
          [x + l * 0.75, y + l * 0.05, z + l * 0.95, 0.002],
        ]
        this.tube({ at, sides: 4, steps: 5, least: 3, kind: TISSUE.wing })
        // Its foot goes to the nearest point of the bone.
        const foot = [x, y, z * this.side]
        let near = bone
        for (let k = bone; k < own.to; k++) if (far(this.#at(k), foot) < far(this.#at(near), foot)) near = k
        this.#move(from, this.points, less(this.#at(near), this.#at(from)))
        this.#turn(from, wing.root, () => -1)
        for (let k = from; k < this.points; k++)
          [list.tissue[k * 4 + 1], list.tissue[k * 4 + 2]] = [list.tissue[near * 4 + 1], wing.lag ?? 0]
      })
  }

  /**
   * Any surface: `at` gives the point at (u, v).
   * @param {object} of
   * @param {number} of.nu
   * @param {number} of.nv
   * @param {(u: number, v: number) => number[]} of.at
   * @param {Across} [of.sway]
   * @param {Across} [of.lag]
   * @param {Across} [of.pulse] how much a beat narrows it
   * @param {Across} [of.glow]
   * @param {number} [of.veins] how close its veins lie
   * @param {boolean} [of.thin] what is behind it shows through
   * @param {boolean} [of.stay] it stands where it was put
   */
  sheet({ nu, nv, at, sway = 0, lag = 0, pulse = 0, glow = 0, veins = 1, thin = false, stay = false }) {
    const e = 1e-3
    this.#part('sheet', (part) => {
      part.stay = stay
      const rows = grid(this.cut(nu, 3), this.cut(nv, 3), (u, v) => {
        /** @param {Across} x */
        const of = (x) => (typeof x === 'function' ? x(u, v) : x)
        const down = less(at(Math.min(1, u + e), v), at(Math.max(0, u - e), v))
        const n = cross(down, less(at(u, Math.min(1, v + e)), at(u, Math.max(0, v - e))))
        const tissue = [thin ? TISSUE.veil : TISSUE.sheet, u, of(lag)]
        return this.#point(
          at(u, v),
          dot(n, n) > 1e-14 ? unit(n) : [0, 1, 0],
          at(0, 0),
          tissue,
          [of(glow), v * veins],
          [0, of(sway), of(pulse), 0],
        )
      })
      part.root = rows[0]
      if (!thin) part.rows = rows
      this.#net(rows, thin ? this.faces.wings : this.faces.flesh, true)
    })
  }

  /**
   * Notes a part and hangs it on those before it. A part made while another is open belongs to that one.
   * @param {What} what
   * @param {(part: Part) => void} make
   */
  #part(what, make) {
    if (this.#open) return make(this.#open)
    /** @type {any} filled by `make` */
    const part = { what, side: this.side, from: this.points, rows: [], hollow: false, winged: false, stay: false }
    this.#open = part
    make(part)
    part.to = this.points
    this.#open = null
    if (this.parts.length && !part.stay) this.#settle(part)
    if (part.rows.length)
      part.carrier = new Carrier(
        part.rows.map((/** @type {number[]} */ row) => row.map((i) => this.#at(i))),
        part.hollow,
      )
    this.parts.push(part)
  }

  /**
   * Brings a part's root down to the nearest skin, a little under it: a thorn on a wing to that wing, all else to flesh
   * or plates. A stiff part moves whole; a plate, a wing and a hem bend at the root alone.
   * @param {Part} part
   */
  #settle(part) {
    const { tissue, limb, root } = this.list
    const wing = part.winged ? this.parts.findLast(({ what }) => what === 'wing') : undefined
    const on = this.parts.filter(
      (one) => one.carrier && (one.what === 'wing') === !!wing && (one.side === part.side || one.side === 1),
    )
    /** The way under the nearest skin; none inside one. @param {number[]} p */
    const under = (p) => {
      let best = [0, 0, 0]
      let least = Infinity
      for (const { carrier } of on) {
        if (!carrier || carrier.apart(p) > least) continue
        const way = carrier.way(p)
        if (!way) return null
        if (dot(way, way) < least) [least, best] = [dot(way, way), way]
      }
      return best.map((v) => v * (1 + SINK / Math.max(Math.sqrt(least), 1e-6)))
    }
    if (wing) for (let i = part.from; i < part.to; i++) limb[i * 4 + 1] = limb[wing.from * 4 + 1]
    if (part.what === 'plate' || part.what === 'wing' || part.what === 'sheet') {
      const reach = part.what === 'wing' ? 0.35 : 1
      const moves = part.root.map((i) => under(this.#at(i)) ?? [0, 0, 0])
      const all = this.#gridded(part)
      for (let i = part.from; i < part.to; i++) {
        const f = Math.max(0, 1 - tissue[i * 4 + 1] / reach)
        const k = i - part.from
        this.#move(
          i,
          i + 1,
          moves[k < all ? k % moves.length : 0].map((v) => v * f * f * (3 - 2 * f)),
        )
      }
      return
    }
    if (part.halo !== undefined) {
      const halo = this.halos[part.halo]
      const way = under(halo)
      if (!way) return
      this.#move(part.from, part.to, way)
      for (let k = 0; k < 3; k++) halo[k] += way[k]
      return
    }
    for (let n = 0; n < 12; n++) {
      const feet = part.root.map((i) => this.#at(i))
      let most = null
      let long = 1e-4
      for (const p of part.what === 'spike' ? [middle(feet)] : feet) {
        const way = under(p)
        if (way && Math.hypot(...way) > long) [long, most] = [Math.hypot(...way), way]
      }
      if (!most) return
      this.#move(part.from, part.to, most)
      if (tissue[part.from * 4] === TISSUE.feeler)
        for (let i = part.from; i < part.to; i++) for (let k = 0; k < 3; k++) root[i * 3 + k] += most[k]
    }
  }

  /** How many of a part's points lie in rows behind its root; a wing's bone comes after them. @param {Part} part */
  #gridded(part) {
    const bone = part.what === 'wing' ? part.rows.length * part.rows[0].length : Infinity
    return Math.min(part.to - part.from, bone)
  }

  /** @param {number} i @returns {number[]} */
  #at(i) {
    const { position: p } = this.list
    return [p[i * 3], p[i * 3 + 1], p[i * 3 + 2]]
  }

  /** @param {number} from @param {number} to @param {number[]} way */
  #move(from, to, way) {
    for (let i = from; i < to; i++) for (let k = 0; k < 3; k++) this.list.position[i * 3 + k] += way[k]
  }

  /**
   * The points since `from` turn round `root`, and the shader takes them for a bone.
   * @param {number} from
   * @param {number[]} root
   * @param {(skin: number) => number} skin
   */
  #turn(from, [x, y, z], skin) {
    const { list } = this
    for (let i = from; i < this.points; i++) {
      list.root.splice(i * 3, 3, x, y, z * this.side)
      list.skin[i * 2] = skin(list.skin[i * 2])
    }
  }

  /**
   * The bone along a wing's front edge.
   * @param {number[]} root
   * @param {number[][]} lead
   * @param {number} thick
   * @param {number} thin
   * @param {{ sides: number, steps: number, lag: number }} more
   * @param {boolean} net it folds as a net does
   */
  #bone(root, lead, thick, thin, more, net) {
    const from = this.points
    this.tube({
      at: EVEN.map((t) => [...along(lead, t), t ? thick * (1 - t) + thin : 0.01]),
      kind: TISSUE.wing,
      ...more,
    })
    this.#turn(from, root, () => -1)
    if (net) for (let i = from; i < this.points; i++) this.list.limb[i * 4 + 1] = 1
  }

  /** Closes a tube, so that no cut end shows. @param {number[]} ring */
  #cap(ring) {
    const { list } = this
    const [first] = ring
    const own = this.points
    list.position.push(...middle(ring.slice(1).map((i) => this.#at(i))))
    for (const [name, size] of Object.entries(SIZES)) {
      const numbers = list[/** @type {keyof typeof SIZES} */ (name)]
      if (name !== 'position') numbers.push(...numbers.slice(first * size, first * size + size))
    }
    for (let k = 0; k + 1 < ring.length; k++) this.#face(own, ring[k], ring[k + 1], this.faces.flesh)
  }

  /** @param {number[]} p @param {number[]} n @param {number[]} root @param {number[]} tissue @param {number[]} skin */
  #point(p, n, root, tissue, skin, limb = STILL) {
    const { list, side } = this
    // A lamp keeps its shape, and so does what stays.
    const whole = tissue[0] === TISSUE.lamp || this.#open?.stay
    const [x, y, z] = whole ? this.#uneven(root).map((v, k) => v + p[k] - root[k]) : this.#uneven(p)
    list.position.push(x, y, z * side)
    list.normal.push(n[0], n[1], n[2] * side)
    list.root.push(root[0], root[1], root[2] * side)
    list.tissue.push(...tissue, side)
    list.skin.push(...skin)
    list.limb.push(...limb)
    return this.points - 1
  }

  /**
   * A point pushed a little aside, never the same on both sides. What lies together is pushed alike.
   * @param {number[]} p
   */
  #uneven([x, y, z]) {
    const g = this.grown
    const w = z * this.side
    return [
      x + g * 0.7 * Math.sin(6.1 * w + 3.7 * y + 1.3),
      y + g * (Math.sin(5.3 * x + 2.9 * w) + 0.6 * Math.sin(11.7 * x - 7.3 * w + 2)),
      z + this.side * g * (Math.sin(4.7 * x + 3.1 * y + w * 2.3 + 0.8) + 0.5 * Math.sin(13.1 * x + 1.1)),
    ]
  }

  /** @param {number[][]} rows @param {number[]} into @param {boolean} out which way its faces look */
  #net(rows, into, out) {
    for (let i = 0; i + 1 < rows.length; i++)
      for (let k = 0; k + 1 < rows[i].length; k++) {
        const [a, b, c, d] = [rows[i][k], rows[i][k + 1], rows[i + 1][k], rows[i + 1][k + 1]]
        if (out) {
          this.#face(a, c, b, into)
          this.#face(b, c, d, into)
        } else {
          this.#face(a, b, c, into)
          this.#face(b, d, c, into)
        }
      }
  }

  /** @param {number} a @param {number} b @param {number} c @param {number[]} into */
  #face(a, b, c, into) {
    this.side > 0 ? into.push(a, b, c) : into.push(a, c, b)
  }
}

/** @param {number[]} a @param {number[]} b */
const far = (a, b) => Math.hypot(...less(a, b))

/**
 * Rows of points at (u, v), both from 0 to 1.
 * @param {number} nu
 * @param {number} nv
 * @param {(u: number, v: number) => number} at
 */
const grid = (nu, nv, at) =>
  Array.from({ length: nu + 1 }, (_, i) => Array.from({ length: nv + 1 }, (_, k) => at(i / nu, k / nv)))
