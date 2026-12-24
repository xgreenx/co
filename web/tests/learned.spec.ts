// What the members learned, as crystals in the space.

import type { Page } from '@playwright/test'
import type { LiveNote } from '../answers.js'
import { drawNothing, expect as soon, test } from './open.js'

test.use({ viewport: { width: 900, height: 600 } })
test.beforeEach(() => test.slow())
const expect = soon.configure({ timeout: 30_000 })

const DAY = 86_400_000
const one = (id: number, last: string | null): LiveNote => ({
  id: `N-${id}`, text: `Note ${id}.`, by: null, since: '2026-05-01T08:00:00Z', repositories: [], roles: [], event: null, question: null, program: null,
  shown: { times: last ? 1 : 0, members: last ? 1 : 0, last },
})

/** Goes over the whole sky with the pointer until it means a crystal. */
const crystal = (page: Page) => page.locator('.space-sky').evaluate((sky) => {
  const canvas = sky.querySelector('canvas')!
  const { left, top, right, bottom } = canvas.getBoundingClientRect()
  for (let y = top + 80; y < bottom - 80; y += 10) for (let x = left + 12; x < right - 60; x += 10) {
    if (document.elementFromPoint(x, y) !== canvas) continue
    canvas.dispatchEvent(new PointerEvent('pointermove', { clientX: x, clientY: y, bubbles: true, pointerType: 'mouse' }))
    if (sky.classList.contains('space-crystal')) return { x, y }
  }
  return null
})

// Breaks: leave `opens()` out of the end of a press; leave `crystals.show` out of the look's change.
test('a press on a crystal opens what we know, and the look has a switch for them', async ({ company, page }) => {
  company.answers['page.notes'] = { notes: Array.from({ length: 40 }, (_, i) => one(100 + i * 7, null)), waiting: 0, unread: 0 }
  company.answers['page.decisions'] = { decisions: [], next: null, unread: 0 }
  await company.open()
  await page.evaluate(drawNothing)
  await company.unfold()
  await page.getByRole('button', { name: 'In 3D' }).click()
  // A phone's menu still lies over the sky.
  if (await page.locator('#under').isVisible()) await page.keyboard.press('Escape')
  await expect.poll(() => crystal(page)).not.toBeNull()
  await page.getByRole('button', { name: 'Look' }).click()
  const pressed = page.getByRole('button', { name: 'What members learned as crystals' })
  await pressed.click()
  await expect(pressed).toHaveAttribute('aria-pressed', 'false')
  await page.keyboard.press('Escape')
  expect(await crystal(page)).toBeNull()
  await page.getByRole('button', { name: 'Look' }).click()
  await pressed.click()
  await page.keyboard.press('Escape')
  const at = (await crystal(page))!
  await page.mouse.click(at.x, at.y)
  await expect(page.locator('#notes')).toBeVisible()
  await expect(page).toHaveURL(/#notes$/)
})

/** The crystals alone; `frame` tells how much light each has, and whether they are drawn at all. */
async function alone(page: Page) {
  await page.evaluate(async () => {
    const { learned } = await import('/space/learned.js' as string)
    const sky = document.body.appendChild(document.createElement('div'))
    const V = { eye: { near: 1 }, seen: () => ({ x: 0, y: 0, deep: 1000, unit: 1 }) }
    const crystals = learned(sky, V, () => false, () => {}, () => {})
    const { geometry } = crystals.object
    Object.assign(window, {
      ask: () => crystals.ask(),
      frame: (at: number) => {
        crystals.frame(at, 0, 500)
        return Array.from({ length: geometry.instanceCount }, (_, i) => geometry.getAttribute('light').getX(i))
      },
    })
    crystals.ask()
  })
  return {
    ask: () => page.evaluate(() => (window as unknown as { ask(): void }).ask()),
    frame: (at: number) => page.evaluate((at) => (window as unknown as { frame(at: number): number[] }).frame(at), at),
  }
}

for (const reducedMotion of ['no-preference', 'reduce'] as const) {
  const still = reducedMotion === 'reduce'
  // Breaks: give each the light of one just used; leave `flares` out of `frame`, or `still` out of it.
  test(`one lately used is brighter than one long unused, and a use ${still ? 'shows without a flare with movement off' : 'flares up'}`, async ({ company, page }) => {
    await page.emulateMedia({ reducedMotion })
    const ago = (days: number) => new Date(Date.now() - days * DAY).toISOString()
    company.answers['page.notes'] = { notes: [one(1, ago(1)), one(2, ago(30)), one(3, null)], waiting: 0, unread: 0 }
    await company.open()
    const crystals = await alone(page)
    await expect.poll(async () => (await crystals.frame(10)).length).toBe(3)
    const [lately, long, never] = await crystals.frame(10)
    expect(lately).toBeGreaterThan(0.6)
    expect(long).toBeLessThan(0.1)
    expect(never).toBe(0)
    company.answers['page.notes'] = { notes: [one(1, ago(1)), one(2, ago(0)), one(3, null)], waiting: 0, unread: 0 }
    await crystals.ask()
    const brightest = async (at: number) => Math.max(...(await crystals.frame(at)))
    if (still) await expect.poll(() => brightest(10.1)).toBeCloseTo(1, 1)
    else await expect.poll(() => brightest(10.1)).toBeGreaterThan(2)
    expect(await brightest(30)).toBeLessThanOrEqual(1)
  })
}
