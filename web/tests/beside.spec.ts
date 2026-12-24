// The card beside the space, and over the whole of a phone.

import type { Page } from '@playwright/test'
import { drawNothing, expect as soon, test } from './open.js'

test.beforeEach(async ({ page }) => {
  test.slow()
  await page.addInitScript(drawNothing)
})
const expect = soon.configure({ timeout: 30_000 })

const card = (page: Page) => page.getByRole('dialog', { name: 'Garden shop' })
const title = (page: Page) => page.locator('.space-title[data-task="T-0001"]:not(.space-unseen)')
const edge = (page: Page) => page.getByRole('separator', { name: 'Width of the card' })
const box = async (page: Page, selector: string) => (await page.locator(selector).boundingBox())!

async function enter(page: Page) {
  await page.addInitScript(() => localStorage.setItem('shape', 'space'))
}
/** Rests the pointer on the planet and answers where. Its words stand below it, above it or at a side, as there is room. */
async function planet(page: Page) {
  // Without motion it stands still between the look and the press, however slow the browser draws.
  await page.emulateMedia({ reducedMotion: 'reduce' })
  let at = { x: 0, y: 0 }
  await expect(async () => {
    const { x, y, width, height } = (await title(page).boundingBox({ timeout: 5_000 }))!
    const middle = { x: x + width / 2, y: y + height / 2 }
    // Where members work on it, its words keep off their ring.
    const ways = [14, 37].flatMap((off) => [{ ...middle, y: y - off }, { ...middle, y: y + height + off }, { ...middle, x: x - off }, { ...middle, x: x + width + off }])
    for (at of ways) {
      await page.mouse.move(at.x, at.y)
      if (await page.locator('.space-sky.space-over').count()) return
    }
    throw new Error('no planet beside its words')
  }).toPass({ timeout: 20_000 })
  return at
}

test.describe('on a laptop', () => {
  test.use({ viewport: { width: 1200, height: 700 } })
  test.beforeEach(({}, info) => test.skip(info.project.name === 'android', 'its browser draws no 3D here'))

  /** Break: leave the lens in the middle of the window, and the planet goes under the card. */
  test('one click opens the card beside the planet, which stays in view', async ({ company, page }, info) => {
    // Few enough parts for a planet: a press on a star flies into it.
    company.answers['page.tasks']!.tasks[0].filled = { done: 6, all: 8 }
    await enter(page)
    await company.open()
    const at = await planet(page)
    await page.mouse.click(at.x, at.y)
    await expect(card(page)).toBeVisible()
    // The flight ends with the planet in the middle of what the card leaves.
    await expect.poll(async () => { const b = await title(page).boundingBox(); return b && Math.abs(b.x + b.width / 2 - 300) }).toBeLessThan(12)
    // How many of them find room depends on how wide the browser's letters are.
    await expect(page.locator('.space-arrow:visible')).not.toHaveCount(0)
    const { x, y } = await box(page, '#card')
    expect(x).toBeGreaterThan(600)
    expect(y).toBeGreaterThan((await box(page, 'header .switch')).height)
    // All in one look: an arrow may go between two.
    const ends = await page.locator('.space-arrow:visible').evaluateAll((arrows) => arrows.map((arrow) => arrow.getBoundingClientRect().right))
    expect(Math.max(...ends)).toBeLessThanOrEqual(600)
    await page.screenshot({ path: info.outputPath('beside.png') })
  })

  /** Break: open the card at the press instead of where the hand lets go without a way. */
  test('a drag that begins on a planet opens nothing', async ({ company, page }) => {
    await enter(page)
    await company.open()
    const at = await planet(page)
    await page.mouse.move(at.x, at.y)
    await page.mouse.down()
    await page.mouse.move(at.x + 90, at.y + 40, { steps: 6 })
    await page.mouse.up()
    await page.waitForTimeout(500)
    await expect(page.locator('#card')).toBeHidden()
    expect(new URL(page.url()).hash).toBe('')
  })

  /** Breaks: keep nothing in the browser; take the side for the width's sign; leave the arrows' layer without a place. */
  test('its width and its side stay after a reload', async ({ company, page }) => {
    await enter(page)
    await company.open('/#task/T-0001')
    await expect(edge(page)).toHaveAttribute('aria-valuenow', '50')
    const { x, y, height } = (await edge(page).boundingBox())!
    await page.mouse.move(x + 12, y + height / 3)
    await page.mouse.down()
    await page.mouse.move(720, 300, { steps: 6 })
    await page.mouse.up()
    await expect(edge(page)).toHaveAttribute('aria-valuenow', '40')
    await page.getByRole('button', { name: 'To the other side' }).click()
    await page.reload()
    await expect(edge(page)).toHaveAttribute('aria-valuenow', '40')
    const left = await box(page, '#card')
    expect(left.x).toBeLessThan(20)
    expect(left.x + left.width).toBeLessThan(480)
    await expect(page.locator('.space-arrow:visible')).not.toHaveCount(0)
    // All in one look: an arrow may go between two.
    const starts = () => page.locator('.space-arrow:visible').evaluateAll((arrows) => arrows.map((arrow) => arrow.getBoundingClientRect().left))
    await expect.poll(async () => Math.min(...(await starts()))).toBeGreaterThanOrEqual(480)
    // At the left, the arrow that points away from the card widens it.
    await edge(page).focus()
    await page.keyboard.press('ArrowRight')
    await expect(edge(page)).toHaveAttribute('aria-valuenow', '42')
  })

  /** Break: hear the key on the card alone, and he flies home under an open card. */
  test('Escape closes it while the space has the keyboard, a page of it first', async ({ company, page }) => {
    await enter(page)
    await company.open()
    await expect(title(page)).toBeVisible()
    await title(page).locator('em').click()
    await expect(card(page).getByRole('heading', { name: 'Needs you' })).toBeVisible()
    const sky = await box(page, '.space-sky')
    await page.mouse.click(sky.x + 40, sky.y + sky.height / 2)
    await page.keyboard.press('Escape')
    await expect(card(page).getByRole('heading', { name: 'Needs you' })).toBeHidden()
    await expect(card(page)).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(page.locator('#card')).toBeHidden()
    await expect(edge(page)).toBeHidden()
  })

  /** Break: leave the card as a pane where no space stands behind it. */
  test('over the flat map it is a window of its own', async ({ company, page }) => {
    await company.open('/#task/T-0001')
    await expect(card(page)).toBeVisible()
    await expect(edge(page)).toBeHidden()
    await expect.poll(() => page.evaluate(() => document.querySelector('#card')!.matches(':modal'))).toBe(true)
  })
})

test.describe('on a phone', () => {
  test.use({ viewport: { width: 390, height: 844 }, hasTouch: true })

  /** Breaks: close at any way of the finger; hear a way down as a swipe. */
  test('a swipe to the right closes it, a short one and one down do not', async ({ company, page }) => {
    await company.open('/#task/T-0001')
    await expect(card(page)).toBeVisible()
    expect(await box(page, '#card')).toMatchObject({ x: 0, y: 0, width: 390, height: 844 })
    const swipe = (right: number, down: number) =>
      page.evaluate(([right, down]) => {
        const card = document.querySelector('#card')!
        const finger = (type: string, part: number) =>
          card.dispatchEvent(new PointerEvent(type, { bubbles: true, pointerId: 7, pointerType: 'touch', clientX: 80 + right * part, clientY: 300 + down * part }))
        finger('pointerdown', 0)
        for (const part of [0.2, 0.4, 0.6, 0.8, 1]) finger('pointermove', part)
        finger('pointerup', 1)
      }, [right, down])
    await swipe(60, 0)
    await swipe(100, 300)
    await page.waitForTimeout(300)
    await expect(card(page)).toBeVisible()
    expect((await box(page, '#card')).x).toBe(0)
    await swipe(200, 20)
    await expect(page.locator('#card')).toBeHidden()
  })

  /** Break: let the card hear a finger that comes down on an input. */
  test('a finger that moves the slider of the glass does not move the card', async ({ company, page }) => {
    await company.open('/#task/T-0001')
    await page.getByRole('button', { name: 'Glass' }).click()
    const slider = page.getByRole('slider', { name: 'How solid the glass is' })
    const moved = await slider.evaluate((input) => {
      const finger = (type: string, x: number) =>
        input.dispatchEvent(new PointerEvent(type, { bubbles: true, pointerId: 7, pointerType: 'touch', clientX: x, clientY: 100 }))
      finger('pointerdown', 120)
      for (const x of [150, 200, 270]) finger('pointermove', x)
      const { translate } = document.querySelector<HTMLElement>('#card')!.style
      finger('pointerup', 270)
      return translate
    })
    expect(moved).toBe('')
    await expect(slider).toBeVisible()
  })
})
