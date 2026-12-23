import { expect, test } from '@playwright/test'
import { type Body, type Places, places, SUN } from '../map/places.js'

const ORBITS = ['now', 'next', 'later', null] as const

/** Tasks of every size on every orbit, the same at each run. */
const bodies = (count: number): Body[] =>
  Array.from({ length: count }, (_, i) => ({
    id: `T-${i}`,
    orbit: ORBITS[(i * 7) % 4],
    radius: 50 + ((i * 29) % 67),
    room: i % 3 ? 64 : 22,
  }))

function sound(all: Body[], { at, rings, wide }: Places) {
  const distances = ORBITS.map((orbit) => rings.get(orbit)!)
  expect(distances).toEqual([...distances].sort((a, b) => a - b))
  const set = all.map(({ id }) => at.get(id)!)
  all.forEach((body, i) => {
    const place = set[i]
    expect(Math.abs(Math.hypot(place.x / wide, place.y) - rings.get(body.orbit)!)).toBeLessThan(2)
    expect(Math.hypot(place.x, place.y)).toBeGreaterThan(SUN + place.radius)
    for (const other of set.slice(0, i)) {
      const apart = Math.hypot(place.x - other.x, place.y - other.y)
      expect(apart).toBeGreaterThanOrEqual(place.radius + place.room + other.radius + other.room)
    }
  })
}

for (const wide of [1.4, 0.72]) {
  test(`every planet is on its orbit and touches none, ${wide} times as wide as high`, () => {
    for (const count of [0, 1, 5, 33, 80]) sound(bodies(count), places(bodies(count), wide))
    const crowd = bodies(12).map((body) => ({ ...body, orbit: 'now' as const }))
    sound(crowd, places(crowd, wide))
  })
}

test('nothing moves when nothing changed, whatever the order of the tasks', () => {
  const all = bodies(33)
  const first = places(all, 1.4)
  expect(places([...all].reverse(), 1.4, first)).toEqual(first)
})

test('a task on another orbit moves, and those that were there stay', () => {
  const all = bodies(12)
  const before = places(all, 1.4)
  const moved = all.map((body) => (body.id === 'T-2' ? { ...body, orbit: 'now' as const } : body))
  const after = places(moved, 1.4, before)
  sound(moved, after)
  for (const { id } of all.filter(({ orbit }) => orbit === 'now')) expect(after.at.get(id)).toEqual(before.at.get(id))
})
