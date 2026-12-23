// Where the members are in the space, reckoned without a page.

import { expect, test } from '@playwright/test'
import type { Act, Standing } from '../answers.js'
import { hides } from '../space/crowd.js'
import { members } from '../space/members.js'
import { Vector3 } from '../three/three.js'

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

test('each is by its task from the first picture, and by the sun without one', () => {
  const { Ada, Bo, Cy } = after(crowd(stands('Ada', 'T-0001'), stands('Bo', null), stands('Cy', 'T-0009')), 0)
  expect(far(Ada!, 'T-0001')).toBeLessThan(25)
  for (const one of [Bo!, Cy!]) expect(Math.hypot(one.at.x, one.at.z)).toBeCloseTo(90 * 1.7, -2)
})

test('an act sends a member to a task, once, and then it goes home', () => {
  const all = crowd(stands('Ada', 'T-0001'))
  const acts = [fly('Ada', 'T-0002')]
  all.play(acts, NOW)
  expect(after(all, 1).Ada!.state).toBe('way')
  const there = after(all, 6).Ada!
  expect(there.state).toBe('work')
  expect(far(there, 'T-0002')).toBeLessThan(25)
  all.play(acts, NOW)
  expect(far(after(all, 16).Ada!, 'T-0001')).toBeLessThan(25)
})

test('what happened before the first answer, or long ago, is not played', () => {
  const all = members(spot)
  all.stand([stands('Ada', 'T-0001')])
  all.play([fly('Ada', 'T-0002')], NOW)
  all.play([fly('Ada', 'T-0002'), fly('Ada', 'T-0002', 60)], NOW)
  expect(far(after(all, 3).Ada!, 'T-0001')).toBeLessThan(25)
})

test('six fly at once, and the others follow', () => {
  const names = Array.from({ length: 9 }, (_, i) => `M${i}`)
  const all = crowd(...names.map((name) => stands(name, 'T-0001')))
  all.stand(names.map((name) => stands(name, 'T-0002')))
  expect(Object.values(after(all, 1)).filter((one) => one.state === 'way')).toHaveLength(6)
  for (const one of Object.values(after(all, 14))) expect(far(one, 'T-0002')).toBeLessThan(25)
})

test('each of nine sent by an act gets there', () => {
  const names = Array.from({ length: 9 }, (_, i) => `M${i}`)
  const all = crowd(...names.map((name) => stands(name, 'T-0001')))
  all.play(names.map((name) => fly(name, 'T-0002')), NOW)
  const there = new Set<string>()
  for (let i = 0; i < 20 * 20; i++) for (const one of all.step(1 / 20)) if (one.state !== 'way' && far(one, 'T-0002') < 25) there.add(one.name)
  expect([...there].sort()).toEqual(names)
})

test('a visitor whose planet goes flies home from where it was', () => {
  const own = new Map(planets)
  const all = members((task) => (task && !own.has(task) ? undefined : spot(task)))
  all.stand([stands('Ada', 'T-0001')])
  all.play([], NOW)
  all.play([fly('Ada', 'T-0002')], NOW)
  const { at } = after(all, 8).Ada!
  own.delete('T-0002')
  const [next] = all.step(1 / 20)
  expect(next!.state).toBe('way')
  expect(Math.abs(next!.at.x - at.x)).toBeLessThan(10)
  expect(far(after(all, 7).Ada!, 'T-0001')).toBeLessThan(25)
})

test('who waits looks at the one it waits for, and who speaks to the owner at the sun', () => {
  const all = crowd(stands('Ada', 'T-0001', { state: 'wait', to: 'Bo' }), stands('Bo', 'T-0002'))
  all.play([{ id: 'say', at: new Date(NOW).toISOString(), act: 'say', from: 'Bo', to: [null], what: 'ask', task: null }], NOW)
  const { Ada, Bo } = after(all, 0.1)
  expect(Ada!.to.x).toBeLessThan(-500)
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
  expect(far(ada, 'T-0002')).toBeLessThan(25)
})

test('a planet hides who is behind it, not who is before or beside it', () => {
  const eye = new Vector3(0, 0, 100)
  const ball = { at: { x: 0, y: 0, z: 0 }, radius: 10 }
  const hidden = [{ x: 0, y: 5, z: -20 }, { x: 0, y: 0, z: 20 }, { x: 15, y: 0, z: -20 }].map((at) => hides(ball, at, eye))
  expect(hidden).toEqual([true, false, false])
})
