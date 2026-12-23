// The members as creatures: built and placed without a browser, so nothing is drawn here.

import { expect, test } from '@playwright/test'
import { MEMBER } from '../space/look.js'
import { creatures } from '../space/look/creatures.js'
import type { Flier } from '../space/members.js'
import { type InstancedMesh, Matrix4, PerspectiveCamera, Vector3 } from '../three/three.js'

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

const flier = (name: string, role: string | null, x = 0): Flier => ({
  name,
  role,
  state: 'work',
  at: { x, y: 0, z: 0 },
  to: { x: 1, y: 0, z: 0 },
})

const bodies = (object: Object) => object.children.filter((one): one is InstancedMesh => 'isInstancedMesh' in one)
const triangles = ({ geometry }: InstancedMesh) => geometry.index!.count / 3
const drawn = (object: Object) => bodies(object).filter(({ count }) => count > 0)

async function flock() {
  const look = creatures()
  await look.paint!()
  return look
}

// Break: raise the `fine` of a kind to 1.5.
test('every kind has a full body and a light one, within what a picture may cost', async () => {
  const { object } = await flock()
  const all = bodies(object)
  expect(all).toHaveLength(24)
  for (const [i, body] of all.entries()) {
    expect(triangles(body)).toBeLessThanOrEqual(i % 2 ? 1150 : 8000)
    for (const name of ['position', 'normal', 'root', 'tissue', 'skin', 'limb'])
      expect(body.geometry.getAttribute(name).array.every(Number.isFinite)).toBe(true)
  }
})

// Break: leave `slice(0, MOST_NEAR)` out.
test('the four largest on the screen are drawn in full, and none from far', async () => {
  const { object, frame } = await flock()
  const crowd = Array.from({ length: 9 }, (_, i) => flier(`dev-${i + 1}`, 'developer', i * 0.01))
  frame(crowd, eye(from(200)), HEIGHT, 0)
  expect(drawn(object).map(({ count }) => count)).toEqual([4, 5])
  frame(crowd, eye(from(10)), HEIGHT, 1)
  expect(drawn(object).map(({ count }) => count)).toEqual([9])
})

// Break: give a role that has no kind none, in place of `ANY`.
test('a member of any role is drawn, in one draw for each kind', async () => {
  const { object, frame } = await flock()
  const strangers = [flier('a', null), flier('b', 'gardener'), flier('c', 'constructor')]
  frame([...strangers, flier('d', 'developer')], eye(from(10)), HEIGHT, 0)
  expect(
    drawn(object)
      .map(({ count }) => count)
      .sort(),
  ).toEqual([1, 3])
})

// Break: leave the turn of the body out of what `frame` answers.
test('what stands lower on the screen reaches further below its place', async () => {
  const { frame } = await flock()
  const up = { ...flier('a', 'performance-engineer'), to: { x: 0.01, y: 1, z: 0 } }
  const [flat, steep] = [flier('b', 'performance-engineer'), up].map((one) => frame([one], eye(from(40)), HEIGHT, 0)[0])
  expect(flat).toBeGreaterThan(0)
  expect(steep).toBeGreaterThan(1.5 * flat)
})

// Breaks: let the small ones circle at half of `far`, or draw them from any distance.
test('small ones circle a large member near by and never touch it', async () => {
  const { object, frame } = await flock()
  const place = new Matrix4()
  for (const second of [0, 3, 6, 9]) {
    frame([flier('lead-1', 'team-lead')], eye(from(40)), HEIGHT, second)
    const [large, small] = drawn(object)
    expect([large.count, small.count]).toEqual([1, 5])
    for (let i = 0; i < 5; i++) {
      small.getMatrixAt(i, place)
      expect(new Vector3().setFromMatrixPosition(place).length()).toBeGreaterThan(1.5 * MEMBER)
    }
  }
  frame([flier('lead-1', 'team-lead')], eye(from(20)), HEIGHT, 10)
  expect(drawn(object).map(({ count }) => count)).toEqual([1])
})
