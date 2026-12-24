// The inside of a big task: where its parts stand, the flight into it and the ways back.

import type { Page } from '@playwright/test'
import type { PlanRow } from '../answers.js'
import { arrange, steps } from '../space/inside/rings.js'
import { type Company, drawNothing, expect as soon, test } from './open.js'

const expect = soon.configure({ timeout: 30_000 })
test.use({ viewport: { width: 900, height: 600 } })
test.beforeEach(() => test.slow())

const part = (id: string, state: 'done' | 'free' | 'blocked', ...after: string[]) => ({ id, state, after })

// Break: in `arrange`, put the open parts first, or let `steps` answer 0 for each.
test('what is done lies inmost, and each part outside those it waits for', () => {
  const { places, rings, reach } = arrange([
    part('last', 'blocked', 'middle', 'done'),
    part('middle', 'blocked', 'first'),
    part('first', 'free', 'done'),
    part('done', 'done'),
  ])
  const far = (id: string) => places.get(id)!.far
  expect(['done', 'first', 'middle', 'last'].toSorted((a, b) => far(a) - far(b))).toEqual(['done', 'first', 'middle', 'last'])
  expect(new Set(['done', 'first', 'middle', 'last'].map(far)).size).toBe(4)
  expect(reach).toBeGreaterThan(Math.max(...rings))
})

// Break: leave out the first `found.set`: it never ends.
test('parts that wait for each other still have a place', () => {
  expect(steps([part('a', 'blocked', 'b'), part('b', 'blocked', 'a')]).size).toBe(2)
})

test('no two of many parts stand in one place', () => {
  const { places } = arrange(Array.from({ length: 233 }, (_, i) => part(`${i}`, i < 195 ? 'done' : 'free')))
  const all = [...places.values()].map(({ angle, far, radius }) => ({ x: Math.cos(angle) * far, y: Math.sin(angle) * far, radius }))
  expect(all).toHaveLength(233)
  for (const [i, a] of all.entries())
    for (const b of all.slice(i + 1)) expect(Math.hypot(a.x - b.x, a.y - b.y)).toBeGreaterThan(a.radius + b.radius)
})

const row = (label: string, state: PlanRow['state'], ...after: string[]): PlanRow =>
  ({ id: label, label, text: label, owners: [], taken: null, state, after, elsewhere: [], words: [] })

function large(company: Company) {
  company.answers['page.tasks']!.tasks[0]!.filled = { done: 7, all: 11 }
  company.answers['page.rows'] = {
    rows: [
      ...Array.from({ length: 7 }, (_, i) => row(`Ready ${i}`, 'done')),
      row('Photos', 'held', 'Ready 1'), row('Prices', 'waiting', 'Ready 2'), row('Launch', 'waiting', 'Photos', 'Prices'),
      row('Old plan', 'dropped'),
    ],
  }
}

const name = (page: Page, words: string) =>
  page.locator('.space-title:not(.space-unseen)').filter({ has: page.locator('strong', { hasText: words }) })

async function enter(page: Page) {
  await page.evaluate(drawNothing)
  await page.getByRole('button', { name: 'In 3D' }).click()
  await expect(name(page, 'Garden shop')).toBeVisible()
  await expect(name(page, 'Bus times')).toBeVisible()
}

const parts = (page: Page) => page.locator('.space-part')

// Breaks: leave the star out of `press`; or leave out `gone`, and the words of the other tasks stay.
for (const still of [false, true])
  test(`a press on a big task flies into it, and Escape leads back${still ? ', without movement' : ''}`, async ({ company, page }) => {
    if (still) await page.emulateMedia({ reducedMotion: 'reduce' })
    large(company)
    await company.open()
    await enter(page)
    expect(company.queries['page.rows']).toBeUndefined()
    await name(page, 'Garden shop').click()
    await expect(name(page, 'Photos')).toHaveText('Photosin work')
    await expect(name(page, 'Prices')).toHaveText('Pricescan begin')
    await expect(name(page, 'Launch')).toHaveText('Launchwaits for Photos and Prices')
    await expect(parts(page)).toHaveCount(3)
    await expect(name(page, 'Bus times')).toHaveCount(0)
    await expect(page.locator('.space-arrow:visible')).toHaveText('5 wait on you')
    await page.keyboard.press('Escape')
    await expect(name(page, 'Bus times')).toBeVisible()
    await expect(parts(page)).toHaveCount(0)
  })

// Breaks: let `AIR` be 0; set the opacity itself in inside.js; or let the star's name give way.
test('the names of the parts keep apart, and the ground of one dims no other', async ({ company, page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' })
  large(company)
  company.answers['page.rows']!.rows = Array.from({ length: 90 }, (_, i) => row(`Piece ${i}`, 'waiting'))
  await company.open()
  await enter(page)
  await name(page, 'Garden shop').click()
  await expect(parts(page)).toHaveCount(90)
  await expect.poll(() => page.locator('.space-title:not(.space-unseen):not([hidden])').count()).toBeGreaterThan(5)
  await expect(name(page, 'Garden shop')).toBeVisible()
  for (const one of await page.locator('.space-part.space-unseen').all()) await expect(one).toHaveCSS('opacity', '0')
  const boxes = await page.locator('.space-title:not(.space-unseen):not([hidden])').evaluateAll((all) => all.map((one) => one.getBoundingClientRect().toJSON() as DOMRect))
  const apart = boxes.flatMap((a, i) => boxes.slice(i + 1).map((b) => Math.max(a.left - b.right, b.left - a.right, a.top - b.bottom, b.top - a.bottom)))
  expect(Math.min(...apart)).toBeGreaterThan(5)
})

// Break: let the arrow `fly(sun)` from inside too: it ends close to the sun, and the tasks lie outside.
test('the arrow at the edge leads out of a task to the whole space', async ({ company, page }) => {
  large(company)
  await company.open()
  await enter(page)
  await name(page, 'Garden shop').click()
  await expect(name(page, 'Photos')).toBeVisible()
  await page.locator('.space-arrow:visible').click()
  await expect(parts(page)).toHaveCount(0)
  await expect(page.locator('.space-sun:not(.space-unseen)')).toBeVisible()
  await expect(name(page, 'Bus times')).toBeVisible()
  await expect(page.locator('.space-arrow:visible')).toHaveCount(0)
})

// Break: let `fly` leave out `task.leave()`.
test('the card of another task leads out of a task to that one', async ({ company, page }) => {
  large(company)
  await company.open()
  await enter(page)
  await name(page, 'Garden shop').click()
  await expect(name(page, 'Photos')).toBeVisible()
  await page.evaluate(() => { location.hash = '#task/T-0003' })
  await expect(page.locator('.space-title[data-task="T-0003"]:not(.space-unseen)')).toBeVisible()
  await expect(parts(page)).toHaveCount(0)
})

// Break: let a flight run by the clock of the wall: it ends while the planet is still on its way back.
test('a slow browser ends the flight out of a task at its planet too', async ({ company, page }) => {
  large(company)
  await company.open()
  await enter(page)
  await name(page, 'Garden shop').click()
  await expect(name(page, 'Photos')).toBeVisible()
  await page.evaluate(() => { window.requestAnimationFrame = (draw) => window.setTimeout(() => draw(performance.now()), 1000) })
  await page.evaluate(() => { location.hash = '#task/T-0003' })
  await expect(parts(page)).toHaveCount(0)
  await expect(page.locator('.space-title[data-task="T-0003"]:not(.space-unseen)')).toBeVisible()
})

test('inside, a press on the star opens the card of the task', async ({ company, page }) => {
  large(company)
  await company.open()
  await enter(page)
  await name(page, 'Garden shop').click()
  await expect(name(page, 'Photos')).toBeVisible()
  await name(page, 'Garden shop').click()
  await expect(page.getByRole('dialog', { name: 'Garden shop' })).toBeVisible()
})

// Break: give `carry` the members, or `shift` the planets, inside a task too.
test('inside, nobody can be taken in the hand, nor the task pulled away', async ({ company, page }) => {
  large(company)
  await company.open()
  await enter(page)
  /** How often one lies under a mouse that goes over the members, from the sign down to the body. */
  const taken = () =>
    page.evaluate(() => {
      const sky = document.querySelector('.space-sky')!
      const signs = [...document.querySelectorAll('.space-sign')].map((sign) => sign.getBoundingClientRect())
      return signs.flatMap(({ x, y }) => [0, 10, 20, 30].map((down) => {
        sky.dispatchEvent(new PointerEvent('pointermove', { bubbles: true, pointerType: 'mouse', clientX: x + 8, clientY: y + 8 + down }))
        return sky.classList.contains('space-take')
      })).filter(Boolean).length
    })
  await expect.poll(taken).toBeGreaterThan(0)
  await name(page, 'Garden shop').click()
  await expect(name(page, 'Photos')).toBeVisible()
  expect(await taken()).toBe(0)
  /** What the line says as a mouse pulls at each place where there is something to pull. */
  const pulled = await page.evaluate(() => {
    const sky = document.querySelector<HTMLElement>('.space-sky')!
    const line = document.querySelector<HTMLElement>('.space-carry')!
    const { width, height } = sky.getBoundingClientRect()
    sky.setPointerCapture = () => {}
    const send = (type: string, clientX: number, clientY: number) =>
      sky.dispatchEvent(new PointerEvent(type, { bubbles: true, pointerId: 7, pointerType: 'mouse', clientX, clientY }))
    const said: string[] = []
    for (let x = 15; x < width; x += 15)
      for (let y = 75; y < height; y += 15) {
        send('pointermove', x, y)
        if (!sky.classList.contains('space-over')) continue
        send('pointerdown', x, y)
        // Past the clear distance of the largest one on the screen.
        send('pointermove', x + 900, y)
        said.push(line.hidden ? '' : line.textContent)
        send('pointercancel', x, y)
      }
    return said
  })
  expect(pulled.length).toBeGreaterThan(0)
  expect(pulled.filter(Boolean)).toEqual([])
  expect(company.sent).toEqual([])
})

// Break: leave `task.in()` out of `tell`: the parts stay, and the playback tells of tasks that nobody sees.
test('a playback asked for inside a task leads out to the whole space', async ({ company, page }) => {
  large(company)
  await page.addInitScript(() => localStorage.setItem('visit', JSON.stringify({ left: '2026-05-04T06:00:00.000Z' })))
  await company.open()
  await enter(page)
  await name(page, 'Garden shop').click()
  await expect(parts(page).first()).toBeVisible()
  await page.getByRole('link', { name: 'Missed' }).click()
  await page.getByRole('button', { name: 'Play it back' }).click()
  // Its first beat tells of the task he is in; the open card holds it there.
  const panel = page.locator('.playback')
  await panel.getByRole('button', { name: 'Garden shop' }).click()
  await expect(page.locator('dialog.card')).toBeVisible()
  await expect(parts(page)).toHaveCount(0)
  await expect(panel).toContainText('1 of 5')
})
