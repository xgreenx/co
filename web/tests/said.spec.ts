// The owner's decisions as stars in the space.

import type { Page } from '@playwright/test'
import type { OwnerSaid } from '../answers.js'
import { DUST } from '../space/look/stones.js'
import { type Company, drawNothing, expect as soon, test } from './open.js'

test.use({ viewport: { width: 900, height: 600 } })
test.beforeEach(() => test.slow())
const expect = soon.configure({ timeout: 30_000 })

const one = (id: number, task: string | null, more: Partial<OwnerSaid> = {}): OwnerSaid =>
  ({ id: `P-${id}`, day: '2026-05-02', task, words: `Words ${id}.`, settles: null, replaced_by: null, ...more })

/** Enough that some lie on a small screen. */
const ten = Array.from({ length: 10 }, (_, i) => one(20 - i, null))

/** Opens the space and waits until its words stand in their places. */
async function enter(company: Company, page: Page) {
  await page.evaluate(drawNothing)
  await company.unfold()
  await page.getByRole('button', { name: 'In 3D' }).click()
  await expect(page.locator('.space-title[data-task="T-0001"]:not(.space-unseen)')).toBeVisible()
  // A phone's menu still lies over the sky.
  if (await page.locator('#under').isVisible()) await page.keyboard.press('Escape')
}

/** Goes over the whole sky with the pointer until it means a star. */
const star = (page: Page) => page.locator('.space-sky').evaluate((sky) => {
  const canvas = sky.querySelector('canvas')!
  const { left, top, right, bottom } = canvas.getBoundingClientRect()
  for (let y = top + 80; y < bottom - 80; y += 12) for (let x = left + 12; x < right - 60; x += 12) {
    if (document.elementFromPoint(x, y) !== canvas) continue
    canvas.dispatchEvent(new PointerEvent('pointermove', { clientX: x, clientY: y, bubbles: true, pointerType: 'mouse' }))
    if (sky.classList.contains('space-star')) return { x, y }
  }
  return null
})

// Break: leave `show(down.star)` out of the end of a press.
test('a press on a star shows the words and their day, and Escape puts them away', async ({ company, page }) => {
  company.answers['page.decisions'] = { decisions: ten, next: null, unread: 0 }
  await company.open()
  await enter(company, page)
  await expect.poll(() => star(page)).not.toBeNull()
  const at = (await star(page))!
  await page.mouse.click(at.x, at.y)
  const words = page.locator('.space-said')
  await expect(words).toContainText(/Words \d+\./)
  await expect(words.locator('time')).toHaveText('2 May')
  await page.locator('.space-sky').press('Escape')
  await expect(words).toBeHidden()
})

// Break: leave `decided.show` out of the look's change.
test('the look has a switch for them, and it is kept', async ({ company, page }) => {
  company.answers['page.decisions'] = { decisions: ten, next: null, unread: 0 }
  await company.open()
  await enter(company, page)
  await expect.poll(() => star(page)).not.toBeNull()
  await company.unfold()
  await page.getByRole('button', { name: 'Look' }).click()
  const pressed = page.getByRole('button', { name: 'Your decisions as stars' })
  await expect(pressed).toHaveAttribute('aria-pressed', 'true')
  await pressed.click()
  await page.keyboard.press('Escape')
  expect(await star(page)).toBeNull()
  // The page opens the space again by itself.
  await page.reload()
  await company.unfold()
  await page.getByRole('button', { name: 'Look' }).click()
  await expect(pressed).toHaveAttribute('aria-pressed', 'false')
})

// Break: ask only when a task's count of decisions changes.
test('a decision without a task is read too when the store moves', async ({ company, page }) => {
  await company.open()
  await enter(company, page)
  const reads: string[] = []
  const times = () => (reads.push(...company.reads()), reads.filter((read) => read === 'page.decisions').length)
  await expect.poll(times).toBe(1)
  company.move('store')
  await expect.poll(times).toBe(2)
})

// Break: leave `decided.clear()` out.
test('they go at once when what may be shown changes', async ({ company, page }) => {
  company.answers['page.decisions'] = { decisions: ten, next: null, unread: 0 }
  await company.open()
  await enter(company, page)
  await expect.poll(() => star(page)).not.toBeNull()
  const at = (await star(page))!
  await page.mouse.click(at.x, at.y)
  await expect(page.locator('.space-said')).toBeVisible()
  company.answers['page.decisions'] = undefined
  company.move('unnamed')
  await expect(page.locator('.space-said')).toBeHidden()
  expect(await star(page)).toBeNull()
})

/** The stars alone, before an eye that has all of them side by side; what `frame` sends to be drawn. */
async function alone(page: Page) {
  await page.evaluate(async () => {
    const { said } = await import('/space/said.js' as string)
    const { Quaternion, Vector3 } = await import('/three/three.js' as string)
    const sky = document.body.appendChild(document.createElement('div'))
    let n = 0
    const V = {
      deep: 1000,
      eye: { near: 1, quaternion: new Quaternion(), position: new Vector3() },
      limit: { far: 1000 },
      size: { w: 9000, h: 9000 },
      room: { left: 0, right: 0 },
      seen: () => ({ x: 1000 + (n++ % 500) * 10, y: 1000, deep: V.deep, unit: 1 }),
    }
    const task = { at: new Vector3(), px: 90, x: 0, y: 0, radius: 40 }
    const stars = said(sky, sky, V, (id: string) => (id === 'T-0001' ? task : undefined), (id: string) => id, () => false, () => {})
    const sun = { x: 0, y: 0, px: 50 }
    const { geometry } = stars.object
    // Of each dot how bright it is.
    const drawn = () => Array.from({ length: geometry.drawRange.count }, (_, i) => geometry.attributes.light.getX(i))
    Object.assign(window, {
      ask: () => stars.ask(),
      frame: (at: number, deep = 1000, covered = false) => {
        V.deep = deep
        n = 0
        stars.frame(at, 1, sun, covered ? [{ x: 0, y: 0, right: 9000, bottom: 9000 }] : [])
        return drawn()
      },
    })
    stars.ask()
  })
  const frame = (at: number, deep?: number, covered?: boolean) =>
    page.evaluate((all) => (window as unknown as { frame(...all: unknown[]): number[] }).frame(...all), [at, deep, covered])
  return {
    frame,
    /** Waits for the answer; then it is 10 s. */
    there: (count: number) => expect.poll(async () => (await frame(5), await frame(10)).length).toBe(count),
    ask: () => page.evaluate(() => (window as unknown as { ask(): void }).ask()),
  }
}

const many = [...Array.from({ length: 20 }, (_, i) => one(100 - i, 'T-0001')), ...Array.from({ length: 20 }, (_, i) => one(60 - i, null))]

// Break: set `first` for every star, or let `come` go to its goal at once.
test('from afar the newest are seen, and the others come up slowly as the eye comes near', async ({ company, page }) => {
  company.answers['page.decisions'] = { decisions: many, next: null, unread: 0 }
  await company.open()
  const stars = await alone(page)
  await stars.there(3 + 10)
  await stars.frame(12)
  const bright = (all: number[]) => all.filter((light) => light > 0.3).length
  const soon = await stars.frame(12.1, 100)
  expect(soon).toHaveLength(40)
  expect(bright(soon)).toBe(13)
  expect(bright(await stars.frame(14, 100))).toBe(40)
})

// Break: leave `count < room` out of `frame`.
test('close to a task of a thousand decisions all that floats keeps to 3,000 points, while one falls in too', async ({ company, page }) => {
  const thousand = Array.from({ length: 1000 }, (_, i) => one(3000 - i, 'T-0001'))
  company.answers['page.decisions'] = { decisions: thousand, next: null, unread: 0 }
  await company.open()
  const stars = await alone(page)
  await stars.there(3)
  await stars.frame(11, 100)
  const near = await stars.frame(13, 100)
  expect(DUST + near.length).toBe(3000)
  company.answers['page.decisions'] = { decisions: [one(3001, 'T-0001'), ...thousand], next: null, unread: 0 }
  await stars.ask()
  // The trail is drawn last, and it ends in nothing.
  await expect.poll(async () => (await stars.frame(13.1, 100)).at(-1)).toBeLessThan(0.001)
  expect(DUST + (await stars.frame(13.2, 100)).length).toBe(3000)
})

// Break: leave the boxes out of `clear`.
test('no star stands before words', async ({ company, page }) => {
  company.answers['page.decisions'] = { decisions: many, next: null, unread: 0 }
  await company.open()
  const stars = await alone(page)
  await stars.there(13)
  expect((await stars.frame(11, 1000, true)).length).toBe(0)
})

for (const reducedMotion of ['no-preference', 'reduce'] as const) {
  // Break: never push into `falls`, or push with movement off too.
  test(`a new one ${reducedMotion === 'reduce' ? 'simply stands there with movement off' : 'falls in and stays'}`, async ({ company, page }) => {
    await page.emulateMedia({ reducedMotion })
    const decisions = [one(1, null)]
    company.answers['page.decisions'] = { decisions, next: null, unread: 0 }
    await company.open()
    const stars = await alone(page)
    await stars.there(1)
    company.answers['page.decisions'] = { decisions: [one(2, null), ...decisions], next: null, unread: 0 }
    await stars.ask()
    const falling = expect.poll(async () => (await stars.frame(10.1)).length)
    if (reducedMotion === 'reduce') await falling.toBe(2)
    else await falling.toBeGreaterThan(50)
    expect((await stars.frame(20)).length).toBe(2)
  })
}
