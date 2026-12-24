import type { Page } from '@playwright/test'
import type { Happened } from '../answers.js'
import { schedule } from '../playback.js'
import { drawNothing, expect as soon, test } from './open.js'

test.beforeEach(async ({ page }) => {
  test.slow()
  await page.addInitScript(drawNothing)
})
const expect = soon.configure({ timeout: 30_000 })

const by = 'dev-1'
const at = (minute: number) => new Date(Date.UTC(2026, 4, 4, 0, minute)).toISOString()
const pr = (number: number) => `https://github.com/acme/shop/pull/${number}`

// Breaks: begin a beat with each event; or drop the last beats instead of the lightest.
test('a long absence fits, and what merged stays in it', () => {
  const night: Happened[] = Array.from({ length: 200 }, (_, i): Happened[] => {
    const task = i % 2 ? 'T-0002' : 'T-0001'
    const did: Happened = { at: at(i), task, by, kind: 'taken', row: null }
    return i % 20 === 19 ? [did, { at: at(i), task, by, kind: 'settled', pr: pr(i), state: 'merged' }] : [did]
  }).flat()
  const { beats, seconds, left } = schedule(night)
  expect(beats.length + left).toBe(200)
  expect(seconds).toBeGreaterThanOrEqual(1.25)
  expect(beats.length * seconds).toBeLessThanOrEqual(40)
  expect(beats.filter(({ words }) => words[0] === '1 pull request merged')).toHaveLength(10)
  expect(beats.map(({ at }) => at)).toEqual(beats.map(({ at }) => at).sort())
})

/** Opens the page as if last left before the sample's day; its clock stands until the test moves it. */
async function away(page: Page, open: () => Promise<void>) {
  await page.clock.install({ time: new Date('2026-05-04T10:00:00Z') })
  await page.addInitScript(() => localStorage.setItem('visit', JSON.stringify({ left: '2026-05-04T06:00:00.000Z' })))
  await open()
  // A read on its way would end with the minute that the clock jumps, and wait for ever to go out again.
  await expect(page.locator('#read')).toContainText('Read at')
  await page.clock.pauseAt(new Date('2026-05-04T10:01:00Z'))
}

async function play(page: Page) {
  await page.getByRole('link', { name: 'Missed' }).click()
  await page.getByRole('button', { name: 'Play it back' }).click()
}

// Breaks: go on under an open card; wait only for a card that the words opened; or leave the map dim at the end.
test('a playback tells task after task, and waits while a card is open', async ({ company, page }) => {
  await away(page, () => company.open())
  await play(page)
  const panel = page.locator('.playback')
  await expect(panel).toContainText('1 of 5')
  await expect(panel).toContainText('Garden shop')
  await expect(page.locator('[data-told]')).toHaveAttribute('data-task', 'T-0001')
  await panel.getByRole('button', { name: 'Garden shop' }).click()
  await expect(page.locator('dialog.card')).toBeVisible()
  await page.clock.fastForward(30_000)
  await expect(panel).toContainText('1 of 5')
  await page.keyboard.press('Escape')
  await expect(page.locator('dialog.card')).toBeHidden()
  await expect(panel).toContainText('2 of 5')
  await expect(page.locator('[data-told]')).toHaveAttribute('data-task', 'T-0002')
  await page.locator('[data-told]').click()
  await expect(page.locator('dialog.card')).toBeVisible()
  await page.clock.fastForward(30_000)
  await expect(panel).toContainText('2 of 5')
  await page.keyboard.press('Escape')
  await expect(page.locator('dialog.card')).toBeHidden()
  await expect(panel).toContainText('3 of 5')
  for (const beat of ['4 of 5', '5 of 5', 'That was all']) {
    await page.clock.fastForward(3000)
    await expect(panel).toContainText(beat)
  }
  await expect(page.locator('.space-telling, .map-telling')).toHaveCount(0)
  await page.clock.fastForward(3000)
  await expect(panel).toHaveCount(0)
})

// Breaks: leave out that another view ends it; or leave the mark of the beat it ended in.
test('a playback ends with Stop, and with another view', async ({ company, page }) => {
  await away(page, () => company.open())
  for (const end of [
    page.getByRole('button', { name: 'Stop', exact: true }),
    page.getByRole('link', { name: 'Versions' }),
  ]) {
    await play(page)
    await expect(page.locator('.playback')).toContainText('1 of 5')
    await end.click()
    await expect(page.locator('.playback')).toHaveCount(0)
    await expect(page.locator('[data-told]')).toHaveCount(0)
  }
})

// Break: mark a planet alone.
test('what happened to an ended task is told at the sun', async ({ company, page }) => {
  company.answers['page.day'] = { events: [{ at: at(500), task: 'T-0009', by, kind: 'resolved' }], titles: { 'T-0009': 'Town map' }, next: null, unread: 0 }
  await away(page, () => company.open())
  await play(page)
  await expect(page.locator('.playback')).toContainText('Town map')
  await expect(page.locator('.space-sun, .map-sun').filter({ visible: true })).toHaveAttribute('data-told')
})

// Break: mark the told planet without moving the view to it.
test('on a phone each told planet stands inside the map', async ({ company, page, isMobile }) => {
  test.skip(!isMobile, 'A computer plays it in the space.')
  await away(page, () => company.open())
  await play(page)
  for (const beat of ['1 of 5', '2 of 5', '3 of 5', '4 of 5', '5 of 5']) {
    await expect(page.locator('.playback')).toContainText(beat)
    await page.clock.runFor(1500)
    const [planet, sky] = await Promise.all(
      ['[data-told]', '.map-sky'].map((one) => page.locator(one).evaluate((it) => it.getBoundingClientRect().toJSON())),
    )
    expect(planet.left, beat).toBeGreaterThanOrEqual(sky.left)
    expect(planet.right, beat).toBeLessThanOrEqual(sky.right)
    expect(planet.top, beat).toBeGreaterThanOrEqual(sky.top)
    expect(planet.bottom, beat).toBeLessThanOrEqual(sky.bottom)
    await page.clock.runFor(1500)
  }
})

// Break: tell a beat without moving the view.
test('whoever stands near one planet sees each told one all the same', async ({ company, page }, { project }) => {
  test.skip(project.name !== 'laptop', 'A phone plays it on the flat map, and one browser is enough for the space.')
  await page.setViewportSize({ width: 900, height: 600 })
  await away(page, () => company.open())
  await page.getByRole('button', { name: 'In 3D' }).click()
  const seen = page.locator('.space-title[data-task]:not(.space-unseen)')
  await page.clock.runFor(1000)
  await expect(seen).toHaveCount(5)
  const words = page.locator('.space-title[data-task="T-0001"]')
  // The first picture gives each name its place.
  await expect.poll(async () => { await page.clock.runFor(100); return (await words.boundingBox())!.x }, { intervals: [20] }).toBeGreaterThan(0)
  const { x, y, width, height } = (await words.boundingBox())!
  await page.mouse.move(x + width / 2, y + height / 2)
  for (let i = 0; i < 60; i++) await page.mouse.wheel(0, -60)
  await page.clock.runFor(3000)
  await expect(seen).toHaveCount(1)
  await play(page)
  const told = page.locator('.space-title[data-told]:not(.space-unseen)')
  for (const beat of ['1 of 5', '2 of 5']) {
    const shown = async () => {
      await page.clock.runFor(100)
      return (await page.locator('.playback').innerText()).includes(beat) && told.isVisible()
    }
    await expect.poll(shown, { message: beat, intervals: [20], timeout: 15_000 }).toBe(true)
  }
})
