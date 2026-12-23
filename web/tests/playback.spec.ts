import type { Page } from '@playwright/test'
import type { Happened } from '../answers.js'
import { schedule } from '../playback.js'
import { expect, test } from './open.js'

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
  await page.clock.pauseAt(new Date('2026-05-04T10:01:00Z'))
}

async function play(page: Page) {
  await page.getByRole('link', { name: 'Missed' }).click()
  await page.getByRole('button', { name: 'Play it back' }).click()
}

// Breaks: go on under an open card; or leave the map dim at the end.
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
  for (const beat of ['3 of 5', '4 of 5', '5 of 5', 'That was all']) {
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
    page.getByRole('button', { name: 'Stop' }),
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
test('what happened to an ended task is told at the sun', async ({ company, page }, { project }) => {
  test.skip(project.name !== 'laptop', 'A phone plays it on the flat map, which has no sun.')
  company.answers['page.day'] = { events: [{ at: at(500), task: 'T-0009', by, kind: 'resolved' }], titles: { 'T-0009': 'Town map' }, next: null, unread: 0 }
  await away(page, () => company.open())
  await play(page)
  await expect(page.locator('.playback')).toContainText('Town map')
  await expect(page.locator('.space-sun')).toHaveAttribute('data-told')
})
