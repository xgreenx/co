// The members as creatures: built and placed without a browser, so nothing is drawn here.

import { expect, test } from '@playwright/test'
import type { OpenAsk } from '../answers.js'
import { crowd } from '../space/crowd.js'
import { type Drawn, MEMBER } from '../space/look.js'
import { creatures } from '../space/look/creatures.js'
import { Body } from '../space/look/creatures/body.js'
import { LAP } from '../space/look/creatures/herd.js'
import { pods } from '../space/look/pods.js'
import { type InstancedMesh, Matrix4, PerspectiveCamera, Quaternion, Vector3 } from '../three/three.js'

type Object = ReturnType<typeof creatures>['object']

/** Half a screen of 900 px shows `MEMBER` with this many px from so far away. */
const HEIGHT = 900
const from = (px: number) => (MEMBER * HEIGHT) / 2 / px

function eye(far: number) {
  const eye = new PerspectiveCamera(90, 1.6, 0.1, 10_000)
  eye.position.set(0, 0, far)
  eye.updateMatrixWorld()
  return eye
}

const flier = (name: string, kind?: string, x = 0): Drawn => ({
  name,
  role: null,
  kind,
  state: 'work',
  at: { x, y: 0, z: 0 },
  to: { x: 1, y: 0, z: 0 },
  place: null,
  close: 0,
  held: 1,
})

const bodies = (object: Object) => object.children.filter((one): one is InstancedMesh => 'isInstancedMesh' in one)
const triangles = ({ geometry }: InstancedMesh) => geometry.index!.count / 3
const drawn = (object: Object) => bodies(object).filter(({ count }) => count > 0)

async function flock() {
  const look = creatures()
  await look.paint!()
  return look
}

// Breaks: raise the `fine` of a kind to 1.5; or leave out how thick a tube is.
test('every kind has a full body and a light one, within what a picture may cost', async () => {
  const { object } = await flock()
  const all = bodies(object)
  expect(all).toHaveLength(24)
  for (const [i, body] of all.entries()) {
    expect(triangles(body)).toBeLessThanOrEqual(i % 2 ? 1150 : 8000)
    for (const name of ['position', 'normal', 'root', 'tissue', 'skin', 'limb'])
      expect(body.geometry.getAttribute(name).array.every(Number.isFinite)).toBe(true)
    // Its limbs say how thick they are, or no thin one is widened.
    const limb = body.geometry.getAttribute('limb')
    expect(Array.from({ length: limb.count }, (_, k) => limb.getW(k)).some((thick) => thick > 0)).toBe(true)
  }
})

// Break: take the narrow side, `Math.min(1, flat)`.
test('a flat limb is as thick as its broad side', () => {
  const body = new Body(1, 0)
  body.tube({ at: [[0, 0, 0, 0.1], [1, 0, 0, 0.1]], flat: 4, sides: 12 })
  const { position, limb } = body.list
  const broad = Math.max(...position.filter((_, i) => i % 3 > 0).map(Math.abs))
  expect(broad).toBeCloseTo(0.4, 2)
  expect(Math.max(...limb)).toBeCloseTo(broad, 2)
})

// Break: leave `slice(0, MOST_NEAR)` out.
test('the four largest on the screen are drawn in full, and none from far', async () => {
  const { object, frame } = await flock()
  const crowd = Array.from({ length: 9 }, (_, i) => flier(`dev-${i + 1}`, 'dart', i * 0.01))
  frame(crowd, eye(from(200)), HEIGHT, 0)
  expect(drawn(object).map(({ count }) => count)).toEqual([4, 5])
  frame(crowd, eye(from(10)), HEIGHT, 1)
  expect(drawn(object).map(({ count }) => count)).toEqual([9])
})

// Break: take the kind as it comes, without a look at `KNOWN`.
test('a member of a kind that is not here is drawn too, in one draw for each kind', async () => {
  const { object, frame } = await flock()
  const strangers = [flier('a'), flier('b', 'gardener'), flier('c', 'constructor')]
  frame([...strangers, flier('d', 'dart')], eye(from(10)), HEIGHT, 0)
  expect(
    drawn(object)
      .map(({ count }) => count)
      .sort(),
  ).toEqual([1, 3])
})

// Break: leave the turn of the body out of what `frame` answers.
test('what stands lower on the screen reaches further below its place', async () => {
  const { frame } = await flock()
  const up = { ...flier('a', 'needle'), to: { x: 0.01, y: 1, z: 0 } }
  const [flat, steep] = [flier('b', 'needle'), up].map((one) => frame([one], eye(from(40)), HEIGHT, 0)[0])
  expect(flat).toBeGreaterThan(0)
  expect(steep).toBeGreaterThan(1.5 * flat)
})

// Breaks: let the small ones circle at half of `far`, or draw them from any distance.
test('small ones circle a large member near by and never touch it', async () => {
  const { object, frame } = await flock()
  const place = new Matrix4()
  for (const second of [0, 3, 6, 9]) {
    frame([flier('lead-1', 'shell')], eye(from(60)), HEIGHT, second)
    const [large, small] = drawn(object)
    expect([large.count, small.count]).toEqual([1, 5])
    for (let i = 0; i < 5; i++) {
      small.getMatrixAt(i, place)
      expect(new Vector3().setFromMatrixPosition(place).length()).toBeGreaterThan(MEMBER)
    }
  }
  frame([flier('lead-1', 'shell')], eye(from(40)), HEIGHT, 10)
  expect(drawn(object).map(({ count }) => count)).toEqual([1])
})

// Breaks: give each role a kind of the page's own; or leave out what `frame` answers.
test('a role is drawn as the creature the company gives it, and its name knows how far down that reaches', async () => {
  const spot = (task: string | null) => ({ at: { x: 0, y: task === 'T-0001' ? 220 * MEMBER : 0, z: 0 }, radius: 11 * MEMBER })
  const look = await flock()
  const all = crowd(look, pods(), spot)
  // One waits for the other, far below it, and so looks straight down.
  const members = (['Ada', 'Bo'] as const).map((name) => ({
    name,
    role: name === 'Ada' ? 'cook' : null,
    state: 'idle' as const,
    since: null,
  }))
  const at = '2026-05-04T10:00:00Z'
  const ask: OpenAsk = {
    id: 'M-0001',
    since: at,
    from: 'Ada',
    to: 'Bo',
    read: null,
    review: false,
    state: 'waiting',
    task: 'T-0001',
  }
  const drawnAs = (kind: string) => {
    all.update({ tasks: { tasks: [], unread: 0 }, members: { members }, look: { creatures: { cook: kind }, sigils: {}, orbits: {}, names: {} } })
    all.live({ moves: { asks: [ask], messages: [], more: false } }, false)
    const {
      drawn: [ada],
    } = all.frame(1, true, [], eye(from(40)), HEIGHT, 1)
    return { reach: ada!.reach, bodies: drawn(look.object).map((one) => look.object.children.indexOf(one)) }
  }
  const [needle, moth] = [drawnAs('needle'), drawnAs('moth')]
  expect(needle.bodies).not.toEqual(moth.bodies)
  const [flat] = look.frame([flier('Cy', 'needle')], eye(from(40)), HEIGHT, 2)
  expect(needle.reach).toBeGreaterThan(1.5 * flat!)
})

// Break: mix the old way and the new one as points, and halfway it looks straight up.
test('a creature turns right round without tipping over', async () => {
  const { object, frame } = await flock()
  const [place, turn, before] = [new Matrix4(), new Quaternion(), new Quaternion()]
  const one = flier('a', 'reviewer')
  let most = 0
  for (let i = 0; i < 90; i++) {
    const to = i ? { x: -1, y: 0.2, z: 0.01 } : { x: 1, y: 0.2, z: 0 }
    frame([{ ...one, to }], eye(from(40)), HEIGHT, 10 + i / 30)
    drawn(object)[0].getMatrixAt(0, place)
    place.decompose(new Vector3(), turn, new Vector3())
    if (i) most = Math.max(most, turn.angleTo(before))
    before.copy(turn)
  }
  expect(before.angleTo(new Quaternion())).toBeGreaterThan(2)
  expect(most).toBeLessThan(0.5)
})

// Break: answer `reaches[i]` as it is.
test('each name knows where to stand, however many members there are', async () => {
  const look = await flock()
  const all = crowd(look, pods(), () => ({ at: { x: 0, y: 0, z: 0 }, radius: 10 }))
  const members = Array.from({ length: 257 }, (_, i) => ({
    name: `m-${i}`,
    role: null,
    state: 'idle' as const,
    since: null,
  }))
  all.update({ tasks: { tasks: [], unread: 0 }, members: { members } })
  const { drawn } = all.frame(1, true, [], eye(from(4)), HEIGHT, 1)
  expect(drawn).toHaveLength(257)
  expect(drawn.filter(({ reach }) => !Number.isFinite(reach))).toEqual([])
})

// Breaks: give the graphics card the beat as it grows, or let a lap be a tenth of a beat longer.
test('a beat stays small, and beginning again shows in no wave', async () => {
  const { object, frame } = await flock()
  const camera = eye(from(10))
  const one: Drawn = { ...flier('a', 'dart'), state: 'way' }
  const beat = () => drawn(object)[0].geometry.getAttribute('live').getX(0)
  let [most, before, step] = [0, 0, 0]
  const jumps: number[] = []
  for (let i = 0; !jumps.length && i < 30_000; i++) {
    frame([one], camera, HEIGHT, i / 10)
    const now = beat()
    most = Math.max(most, now)
    // The slowest wave and the finest factor of the two shaders.
    const off = (factor: number) => Math.abs(Math.sin(factor * now) - Math.sin(factor * (before + step)))
    if (now < before) jumps.push(...[0.01, 0.352].map(off))
    step = now - before
    before = now
  }
  expect(most).toBeLessThanOrEqual(LAP)
  expect(jumps).toHaveLength(2)
  expect(Math.max(...jumps)).toBeLessThan(0.02)
})
