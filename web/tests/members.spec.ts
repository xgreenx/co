// Where the members are in the space, reckoned without a page.

import { expect, test } from '@playwright/test'
import type { Act, Standing } from '../answers.js'
import { hides } from '../space/crowd.js'
import { members } from '../space/members.js'
import { LASTS, trails } from '../space/trails.js'
import { PerspectiveCamera, Vector3 } from '../three/three.js'

const NOW = Date.parse('2026-05-04T10:00:00Z')
const planets = new Map([['T-0001', { x: 300, y: 0, z: 0 }], ['T-0002', { x: -300, y: 0, z: 0 }]])
const spot = (task: string | null) => {
  const at = task === null ? { x: 0, y: 0, z: 0 } : planets.get(task)
  return at && { at, radius: task === null ? 90 : 10 }
}
const stands = (name: string, task: string | null, more: Partial<Standing> = {}): Standing =>
  ({ name, role: 'gardener', state: 'work', task, to: null, ...more })
const fly = (who: string, task: string, seconds = 0): Act =>
  ({ id: `${who} ${task} ${seconds}`, at: new Date(NOW - seconds * 1000).toISOString(), act: 'fly', who, task })

function crowd(...standings: Standing[]) {
  const all = members(spot)
  all.stand(standings)
  all.play([], NOW)
  return all
}
/** Who is where after some seconds, at 20 pictures each. */
function after(all: ReturnType<typeof members>, seconds: number) {
  let shown = all.step(0)
  for (let i = 0; i < seconds * 20; i++) shown = all.step(1 / 20)
  return Object.fromEntries(shown.map((one) => [one.name, one]))
}
const far = (one: { at: { x: number, z: number } }, task: string) => {
  const { x, z } = planets.get(task)!
  return Math.hypot(one.at.x - x, one.at.z - z)
}

/** How wide the sun's ring is; it leans, so it is measured from above. */
const SUNS = 90 * 2.2
const wide = ({ x, z }: { x: number, z: number }) => Math.hypot(x, z)

/** The longest wait for the right moment and the longest flight, seconds. */
const LANDED = 40

test('each is by its task from the first picture, and by the sun without one', () => {
  const { Ada, Bo, Cy } = after(crowd(stands('Ada', 'T-0001'), stands('Bo', null), stands('Cy', 'T-0009')), 0)
  expect(far(Ada!, 'T-0001')).toBeLessThan(30)
  for (const one of [Bo!, Cy!]) expect(wide(one.at)).toBeCloseTo(SUNS, 3)
})

// Break: leave `send` out of `step`.
test('a member flies to its new task, and circles it', () => {
  const all = crowd(stands('Ada', 'T-0001'))
  all.stand([stands('Ada', 'T-0002')])
  const states = new Set<string>()
  for (let i = 0; i < LANDED * 20; i++) states.add(all.step(1 / 20)[0]!.state)
  expect([...states].sort()).toEqual(['way', 'work'])
  const { at } = after(all, 0).Ada!
  const later = after(all, 10).Ada!
  expect(far(later, 'T-0002')).toBeLessThan(30)
  expect(Math.hypot(later.at.x - at.x, later.at.z - at.z)).toBeGreaterThan(15)
})

// Break: let `play` set `visit` for a flight.
test('nothing but another task sends a member off, only the past does while it is played', () => {
  const all = crowd(stands('Ada', 'T-0001'))
  all.play([fly('Ada', 'T-0002')], NOW)
  for (let i = 0; i < LANDED * 20; i++) expect(all.step(1 / 20)[0]!.state).toBe('work')
  all.again([fly('Ada', 'T-0002')])
  const seen = new Set<string>()
  for (let i = 0; i < 2 * LANDED * 20; i++) {
    const [one] = all.step(1 / 20)
    if (one!.state === 'work' && far(one!, 'T-0002') < 30) seen.add('there')
  }
  expect([...seen]).toEqual(['there'])
  expect(far(after(all, 0).Ada!, 'T-0001')).toBeLessThan(30)
})

// Break: let `goal` answer the task of one at rest.
test('who stops working stays for a short rest, and then flies to the sun', () => {
  const all = crowd(stands('Ada', 'T-0001'))
  all.stand([stands('Ada', 'T-0001', { state: 'rest' })])
  expect(far(after(all, 110).Ada!, 'T-0001')).toBeLessThan(30)
  const { at } = after(all, 10 + LANDED).Ada!
  expect(wide(at)).toBeCloseTo(SUNS, 3)
})

test('six fly at once, and the others follow', () => {
  const names = Array.from({ length: 9 }, (_, i) => `M${i}`)
  const all = crowd(...names.map((name) => stands(name, 'T-0001')))
  all.stand(names.map((name) => stands(name, 'T-0002')))
  let most = 0
  for (let i = 0; i < 2 * LANDED * 20; i++) most = Math.max(most, all.step(1 / 20).filter((one) => one.state === 'way').length)
  expect(most).toBeGreaterThan(1)
  expect(most).toBeLessThanOrEqual(6)
  for (const one of Object.values(after(all, 0))) expect(far(one, 'T-0002')).toBeLessThan(30)
})

// Break: give all at one planet the same seat.
test('those at one planet keep apart', () => {
  const shown = Object.values(after(crowd(...Array.from({ length: 5 }, (_, i) => stands(`M${i}`, 'T-0001'))), 3))
  for (const [i, a] of shown.entries())
    for (const b of shown.slice(i + 1)) expect(Math.hypot(a.at.x - b.at.x, a.at.y - b.at.y, a.at.z - b.at.z)).toBeGreaterThan(5)
})

// Break: answer `{ waits: 0, takes }` from `aligned`, or give the flight a pace of its own at its ends.
test('a member leaves and lands without a sharp bend or a jump', () => {
  for (let seat = 0; seat < 8; seat++) {
    const names = Array.from({ length: seat + 1 }, (_, i) => `M${i}`)
    const all = crowd(...names.map((name) => stands(name, 'T-0001')))
    all.stand(names.map((name, i) => stands(name, i === seat ? 'T-0002' : 'T-0001')))
    let was: { x: number, y: number, z: number } | undefined
    let way: Vector3 | undefined
    let bend = 0
    for (let i = 0; i < LANDED * 20; i++) {
      const { at } = all.step(1 / 20)[seat]!
      if (was) {
        const next = new Vector3(at.x - was.x, at.y - was.y, at.z - was.z)
        expect(next.length()).toBeLessThan(15)
        if (way) bend = Math.max(bend, next.angleTo(way))
        way = next
      }
      was = { ...at }
    }
    expect(bend).toBeLessThan(0.1)
  }
})

test('one whose planet goes flies on from where it was', () => {
  const own = new Map(planets)
  const all = members((task) => (task && !own.has(task) ? undefined : spot(task)))
  all.stand([stands('Ada', 'T-0001')])
  all.play([], NOW)
  const { at } = after(all, 8).Ada!
  own.delete('T-0001')
  const [next] = all.step(1 / 20)
  expect(Math.hypot(next!.at.x - at.x, next!.at.z - at.z)).toBeLessThan(10)
  const home = after(all, LANDED).Ada!.at
  expect(wide(home)).toBeCloseTo(SUNS, 3)
})

// Break: leave `close` out of `hover`, or out of the flight.
test('who asks the owner comes closer to the sun, and leaves from there', () => {
  const all = crowd(stands('Bo', null, { state: 'wait' }))
  const { at } = after(all, 5).Bo!
  expect(wide(at)).toBeCloseTo(SUNS * 0.7, 3)
  all.stand([stands('Bo', 'T-0001')])
  const [next] = all.step(1 / 20)
  expect(Math.hypot(next!.at.x - at.x, next!.at.y - at.y, next!.at.z - at.z)).toBeLessThan(5)
})

test('who waits looks at the one it waits for, and who speaks to the owner at the sun', () => {
  const all = crowd(stands('Ada', 'T-0001', { state: 'wait', to: 'Bo' }), stands('Bo', 'T-0002'))
  all.play([{ id: 'say', at: new Date(NOW).toISOString(), act: 'say', from: 'Bo', to: [null], what: 'ask', task: null }], NOW)
  const { Ada, Bo } = after(all, 0.1)
  const vector = ({ x, y, z }: { x: number, y: number, z: number }) => new Vector3(x, y, z)
  expect(vector(Bo!.at).sub(vector(Ada!.at)).angleTo(vector(Ada!.to))).toBeLessThan(0.01)
  expect(Bo!.state).toBe('ask')
  expect(Bo!.to.x).toBeGreaterThan(250)
  expect(after(all, 5).Bo!.state).toBe('work')
})

test('without motion each is at its place at once', () => {
  const all = crowd(stands('Ada', 'T-0001'))
  all.step(0, true)
  all.stand([stands('Ada', 'T-0002')])
  const [ada] = all.step(0, true)
  expect(ada.state).toBe('work')
  expect(far(ada, 'T-0002')).toBeLessThan(30)
})

test('a planet hides who is behind it, not who is before or beside it', () => {
  const eye = new Vector3(0, 0, 100)
  const ball = { at: { x: 0, y: 0, z: 0 }, radius: 10 }
  const hidden = [{ x: 0, y: 5, z: -20 }, { x: 0, y: 0, z: 20 }, { x: 15, y: 0, z: -20 }].map((at) => hides(ball, at, eye))
  expect(hidden).toEqual([true, false, false])
})

// Breaks: leave those at rest out of what `trails` gets; draw them from where they are now; leave out `gap`; wait for the
// next step to lay the first place after a rest.
test('a trail fades where it was laid once its member rests, and the way at rest is never drawn', () => {
  const lines = trails()
  const { geometry } = lines.object
  let second = 0
  /** Flies on for some seconds, a unit in each, and answers each piece of the ribbon that has light: from where to where. */
  const seen = (seconds: number, rests: boolean) => {
    for (let i = 0; i < Math.round(seconds * 10); i++) {
      second += 0.1
      const flier = { name: 'Ada', role: null, at: { x: second, y: 0, z: 0 }, to: { x: 1, y: 0, z: 0 }, place: null, close: 0, held: 0, state: 'work' as const }
      lines.frame([{ ...flier, colour: '#ffffff', rests }], () => undefined, new PerspectiveCamera(), 900, second)
    }
    const [position, left] = [geometry.getAttribute('position'), geometry.getAttribute('left')]
    const drawn = Array.from({ length: geometry.drawRange.count / 6 }, (_, i) => i * 2)
    return drawn.flatMap((k) => (left.getX(k) + left.getX(k + 2) > 0 ? [[position.getX(k), position.getX(k + 2)]] : []))
  }
  expect(Math.max(...seen(5, false).flat())).toBeCloseTo(5, 3)
  const rested = seen(3.1, true)
  expect(rested.length).toBeGreaterThan(20)
  expect(Math.max(...rested.flat())).toBeLessThanOrEqual(5.001)
  // From the first picture on, half a step before the next place is due.
  const longest = (pieces: number[][]) => Math.max(...pieces.map(([from, to]) => Math.abs(from! - to!)))
  expect(longest(seen(0.1, false))).toBeLessThan(0.5)
  const again = seen(0.9, false)
  expect(longest(again)).toBeLessThan(0.5)
  expect(Math.max(...again.flat())).toBeCloseTo(9.1, 3)
  expect(seen(LASTS + 1, true)).toEqual([])
})
