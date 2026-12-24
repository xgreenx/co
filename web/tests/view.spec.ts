// The flight alone, without a page: where things stand on the screen after what the hand did.

import { view } from '../space/view.js'
import { expect, test } from './open.js'

const planet = { x: 300, y: 0, z: -200 }

function flight(slant = 0.92) {
  const V = view()
  V.resize(900, 600)
  V.limit.outer = 1000
  V.at.slant = slant
  V.step(0, 0)
  return V
}

for (const [from, slant] of [['above', 0.92], ['below', -0.92]] as const) {
  test(`what lies in the middle follows the pointer, seen from ${from}`, () => {
    const V = flight(slant)
    const { x, y } = V.seen({ x: 0, y: 0, z: 0 })
    V.pull(30, 20)
    const now = V.seen({ x: 0, y: 0, z: 0 })
    expect(now.x - x).toBeCloseTo(30, -0.5)
    expect(now.y - y).toBeCloseTo(20, -0.5)
  })

  test(`a zoom keeps what is under the pointer there, seen from ${from}`, () => {
    const V = flight(slant)
    // High over the planets, where a look from below meets none of their plane.
    const high = { ...planet, y: 1000 }
    V.at.y = high.y
    V.at.far = 1000
    V.step(0, 0)
    const { x, y } = V.seen(high)
    V.zoom(3, { x, y, to: null, least: 100 })
    for (let i = 1; i < 200; i++) V.step(i * 16, 0.016)
    const now = V.seen(high)
    expect(V.at.far).toBeLessThan(1000 / 2.9)
    expect(Math.hypot(now.x - x, now.y - y)).toBeLessThan(1)
  })
}

test('a zoom comes as close to a planet that travels on as to one that stands', () => {
  const ends = [0, 1].map((way) => {
    const V = flight()
    const spot = { ...planet }
    V.zoom(20, { ...V.seen(spot), to: spot, least: 60 })
    for (let i = 1; i < 200; i++) {
      spot.x += way
      V.step(i * 16, 0.016)
    }
    return V.seen(spot)
  })
  expect(ends[1].x).toBeCloseTo(ends[0].x, 0)
  expect(ends[1].y).toBeCloseTo(ends[0].y, 0)
})

test('a flight takes over from a key', () => {
  const V = flight()
  V.keys([1, 0, 0], true)
  V.step(0, 0.1)
  V.fly(null, { far: 3000, usual: true, still: false })
  let now = 1
  while (V.step((now += 16), 0.016)) if (now > 6000) break
  expect(V.at.x).toBe(0)
  expect(now).toBeLessThan(3000)
})

test('a key carries as far at 30 pictures a second as at 120, and stops when it is let go', () => {
  const ways = [30, 120].map((pictures) => {
    const V = flight()
    V.keys([1, 0, 0], true)
    for (let i = 0; i < pictures; i++) V.step(0, 1 / pictures)
    const way = V.at.x
    V.keys([0, 0, 0], false)
    let more = 0
    while (V.step(0, 1 / pictures)) more++
    expect(more).toBeLessThan(pictures * 1.5)
    return way
  })
  expect(ways[0]).toBeGreaterThan(1200)
  expect(Math.abs(ways[0] / ways[1] - 1)).toBeLessThan(0.04)
})

test('a key that is only tapped moves the view too', () => {
  const V = flight()
  V.keys([0, 0, 1], true)
  V.keys([0, 0, 0], false)
  for (let i = 0; i < 60; i++) V.step(0, 1 / 60)
  expect(V.at.z).toBeLessThan(-50)
})

test('the space is never lost', () => {
  const V = flight()
  V.keys([1, 1, 0], true)
  for (let i = 0; i < 2000; i++) V.step(0, 1 / 60)
  expect(Math.hypot(V.at.x, V.at.z)).toBeCloseTo(3000)
  expect(V.at.y).toBeCloseTo(1500)
  V.fly(null, { far: 3000, usual: true, still: true })
  expect([V.at.x, V.at.y, V.at.z]).toEqual([0, 0, 0])
})
