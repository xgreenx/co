// A merged request sends a pod round its task's planet. Reckoned without a page, so nothing is drawn here.

import { expect, test } from '@playwright/test'
import type { Happened } from '../answers.js'
import { crowd } from '../space/crowd.js'
import { type Pod, POD } from '../space/look.js'
import { pods } from '../space/look/pods.js'
import { Group, type InstancedBufferGeometry, type Mesh, PerspectiveCamera } from '../three/three.js'

const eye = new PerspectiveCamera()
const merged = (pr: string, task = 'T-0001'): Happened =>
  ({ kind: 'settled', pr, state: 'merged', at: new Date().toISOString(), task, by: null })

function space() {
  const planets = new Map([['T-0001', { at: { x: 300, y: 0, z: 0 }, radius: 10 }]])
  let shown: Pod[] = []
  const flock = { object: new Group(), frame: () => [], close() {} }
  const all = crowd(flock, { object: new Group(), lasts: 11, frame: (now) => { shown = now }, close() {} }, (task) => planets.get(task ?? ''))
  return {
    planets,
    hear: (...events: Happened[]) =>
      all.live({ day: { events, titles: {}, next: null, unread: 0 }, moves: { asks: [], messages: [], more: false } }, true),
    again: all.again,
    at(seconds: number, still = false) {
      const { flies } = all.frame(0, still, [], eye, 900, seconds)
      expect(flies).toBe(shown.length > 0)
      return shown
    },
  }
}

// Breaks: send a pod for each act of a request; or leave the filter of `flights` out.
test('a request that is merged sends one pod, which stays with its planet until it has landed', () => {
  const { planets, hear, at } = space()
  const old = merged('old')
  hear(old)
  expect(at(5)).toEqual([])
  const now = [old, merged('new'), merged('elsewhere', 'T-0009'), { ...merged('open'), state: 'open' } as Happened]
  hear(...now)
  hear(...now)
  expect(at(6)).toEqual([{ at: { x: 300, y: 0, z: 0 }, radius: 10, since: 5, seed: expect.any(Number) }])
  planets.set('T-0001', { at: { x: 0, y: 0, z: 300 }, radius: 10 })
  expect(at(15)[0].at).toEqual({ x: 0, y: 0, z: 300 })
  expect(at(16)).toEqual([])
})

test('without motion, or without its planet, no pod flies', () => {
  const { planets, hear, at } = space()
  hear()
  const one = merged('one')
  hear(one)
  expect(at(1, true)).toEqual([])
  hear(one, merged('two'))
  expect(at(2)).toHaveLength(1)
  planets.clear()
  expect(at(3)).toEqual([])
})

// Break: leave `slice(-MOST)` out.
test('sixteen pods at most are drawn, in two draws', () => {
  const { object, lasts, frame } = pods()
  const all = Array.from({ length: 20 }, (_, i) => ({ at: { x: i, y: 0, z: 0 }, radius: 10, since: 0, seed: i / 20 }))
  frame(all, POD, 900, 1)
  const counts = () => object.children.map((one) => ((one as Mesh).geometry as InstancedBufferGeometry).instanceCount)
  expect(object.visible).toBe(true)
  expect(counts()).toEqual([16, 16])
  frame(all, POD, 900, lasts)
  expect(object.visible).toBe(false)
})

// Break: send pods for new acts alone.
test('a request that was merged long ago sends its pod again in a playback', () => {
  const { again, at } = space()
  const id = 'old'
  again([{ id, at: '2026-05-04T07:00:00+00:00', act: 'moon', task: 'T-0001', pr: id, what: 'merged' }])
  expect(at(1)).toHaveLength(1)
})
