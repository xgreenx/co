// The planets alone, each before a dark ground with the sun to its left.

import type { Page } from '@playwright/test'
import { kind } from '../planets.js'
import { expect, test } from './open.js'

const KINDS = ['cracked', 'ocean', 'violet', 'gas', 'ice', 'swirl'] as const

/** An id whose planet is of this kind. */
const one = (wanted: string) => Array.from({ length: 99 }, (_, i) => `T-${i}`).find((id) => kind(id) === wanted)!

/**
 * How bright the picture of a planet is left and right of its middle, 0 to 255, how many of its dots are lit, and how
 * many its ground changes.
 */
const seen = (page: Page, id: string, share: number) =>
  page.evaluate(async ({ id, share }) => {
    const files = ['/space/look/worlds.js', '/three/three.js']
    const [{ worlds }, T] = await Promise.all(files.map((file) => import(file)))
    const renderer = new T.WebGLRenderer({ preserveDrawingBuffer: true })
    renderer.setSize(120, 120)
    const planet = worlds({ id, seed: 7 })
    planet.part(share)
    planet.group.position.set(1000, 0, 0)
    const scene = new T.Scene().add(planet.group)
    const eye = new T.PerspectiveCamera(32, 1, 1, 40_000)
    eye.position.set(1000, 0, planet.radius * 5)
    eye.updateMatrixWorld()
    scene.updateMatrixWorld()
    planet.move({ time: 0, turn: new T.Quaternion(), lean: new T.Vector3(), pull: new T.Vector3(), stir: 0 })
    const picture = () => {
      renderer.render(scene, eye)
      const paper = new OffscreenCanvas(120, 120).getContext('2d')!
      paper.drawImage(renderer.domElement, 0, 0)
      return paper.getImageData(0, 0, 120, 120).data
    }
    const bare = picture()
    await planet.paint(renderer)
    const data = picture()
    const sides = [0, 0]
    let [lit, ground] = [0, 0]
    for (let i = 0; i < 120 * 120; i++) {
      const light = Math.max(data[i * 4]!, data[i * 4 + 1]!, data[i * 4 + 2]!)
      sides[i % 120 < 60 ? 0 : 1]! += light / (60 * 120)
      if (light > 12) lit++
      if ([0, 1, 2].some((one) => Math.abs(data[i * 4 + one]! - bare[i * 4 + one]!) > 8)) ground++
    }
    planet.close()
    renderer.dispose()
    return { left: sides[0]!, right: sides[1]!, lit, ground }
  }, { id, share })

// The cracked planet and the swirl shine by themselves. Break: light a planet from the other side.
for (const lit of ['ocean', 'violet', 'gas', 'ice']) {
  test(`the ${lit} planet is bright towards the sun and dark behind`, async ({ company, page }) => {
    await company.open()
    const { left, right } = await seen(page, one(lit), 1)
    expect(left).toBeGreaterThan(right * 1.8)
  })
}

// Break: leave the ground of a planet out.
test('a planet of each kind is seen, whether its task is begun or done', async ({ company, page }) => {
  await company.open()
  for (const kind of KINDS) {
    expect((await seen(page, one(kind), 1)).ground, `the ground of ${kind}`).toBeGreaterThan(400)
    for (const share of [0, 1]) expect((await seen(page, one(kind), share)).lit, `${kind} at ${share}`).toBeGreaterThan(400)
  }
})

// Break: let a planet go of its ground at once, also while the ground is being painted.
test('planets of a kind share one ground and one mist, and the last one takes both along', async ({ company, page }) => {
  await company.open()
  const left = await page.evaluate(async (id) => {
    const files = ['/space/look/worlds.js', '/three/three.js']
    const [{ worlds }, { WebGLRenderer }] = await Promise.all(files.map((file) => import(file)))
    const renderer = new WebGLRenderer()
    const kept = () => renderer.info.memory.textures as number
    const [one, two, gone] = [1, 2, 3].map((seed) => worlds({ id, seed }))
    await Promise.all([one.paint(renderer), two.paint(renderer)])
    const both = kept()
    one.close()
    await new Promise((next) => setTimeout(next))
    const second = kept()
    two.close()
    await new Promise((next) => setTimeout(next))
    const none = kept()
    const painting = gone.paint(renderer)
    gone.close()
    await painting
    await new Promise((next) => setTimeout(next))
    return { both, second, none, early: kept() }
  }, one('ocean'))
  expect(left).toEqual({ both: 2, second: 2, none: 0, early: 0 })
})
