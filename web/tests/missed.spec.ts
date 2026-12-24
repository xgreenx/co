import type { Page } from '@playwright/test'
import type { Happened } from '../answers.js'
import { changes } from '../missed.js'
import { expect, test } from './open.js'

const at = (minute: number) => `2026-05-04T10:0${minute}:00+00:00`
const pr = (number: number) => `https://github.com/acme/shop/pull/${number}`
const HOUR_MS = 3_600_000

/** Leaves the page as if that had been `ago` milliseconds ago, and opens it again. */
async function back(page: Page, ago: number) {
  const left = new Date(Date.now() - ago).toISOString()
  // The page writes its own moment as it goes; this one stands for it.
  await page.addInitScript((left) => {
    if (sessionStorage.getItem('back') === left) return
    sessionStorage.setItem('back', left)
    const visit = JSON.parse(localStorage.getItem('visit') ?? '{}')
    localStorage.setItem('visit', JSON.stringify({ ...visit, left }))
  }, left)
  await page.reload()
  return left
}

/** Break: take what waits from the blockers in the events, count a pull request once for each event, or put the latest
 * task before the one that waits. */
test('a task says what became of it, and one that waits on the owner comes first', () => {
  const event = { by: 'dev-1' }
  const events: Happened[] = [
    { ...event, at: at(0), task: 'T-0001', kind: 'blocked', to: 'owner' },
    { ...event, at: at(0), task: 'T-0001', kind: 'blocked', to: 'owner' },
    { ...event, at: at(1), task: 'T-0001', kind: 'resolved' },
    { ...event, at: at(2), task: 'T-0002', kind: 'blocked', to: 'owner' },
    { ...event, at: at(4), task: 'T-0002', kind: 'linked', pr: pr(1) },
    { ...event, at: at(5), task: 'T-0002', kind: 'linked', pr: pr(2) },
    { ...event, at: at(6), task: 'T-0002', kind: 'settled', pr: pr(1), state: 'merged' },
    { ...event, at: at(7), task: 'T-0003', kind: 'created' },
    { ...event, at: at(8), task: 'T-0003', kind: 'moved', to: 'now' },
    { ...event, at: at(8), task: 'T-0005', kind: 'stepped', step: 'done' },
    { ...event, at: at(9), task: 'T-0004', kind: 'taken', row: null },
  ]
  expect(changes(events, new Set(['T-0001', 'T-0009'])).map(({ task, words }) => [task, ...words])).toEqual([
    ['T-0001', 'waits on you'],
    ['T-0002', '1 pull request merged', '1 opened'],
    ['T-0004', 'worked on'],
    ['T-0003', 'new', 'now on Now'],
    ['T-0005', 'done'],
  ])
})

/** Break: ask from the moment with a `Z`, take the titles from the open tasks alone, leave the row of
 * views where it stands, or say nothing of a task whose log is not read. */
test('the owner reads what changed since the last visit', async ({ company, page }, info) => {
  await company.open()
  await page.getByRole('link', { name: 'Missed' }).click()
  const view = page.getByRole('region', { name: 'What did I miss?' })
  await expect(view).toContainText('This is your first visit')
  company.answers['page.day']!.unread = 2
  const asked = page.waitForRequest((request) => request.url().includes('/page.day?'))
  const left = await back(page, HOUR_MS)
  expect(new URL((await asked).url()).searchParams.get('since')).toBe(left.replace(/\.\d+Z$/, '+00:00'))
  await expect(page.getByRole('link', { name: 'Missed' })).toBeInViewport({ ratio: 0.9 })
  await expect(view.getByRole('heading')).toHaveText('4 tasks changed, 1 pull request merged, 1 new task')
  await expect(view.locator('li').first()).toContainText('waits on you')
  await expect(view.locator('li', { hasText: 'Town map' })).toContainText('worked on')
  await expect(view).toContainText('2 tasks not read whole')
  await expect(view.locator('li').last()).toContainText('Recipe book')
  const wider = await page.evaluate(() => document.documentElement.scrollWidth > innerWidth)
  expect(wider).toBe(false)
  await page.screenshot({ path: info.outputPath('missed.png'), fullPage: true })
  await view.locator('li button').first().click()
  await expect(page.getByRole('dialog')).toBeVisible()
})

/** Breaks: begin a new visit at each load, forget what the owner has not read, or take a list that was cut for a whole one. */
test('what happened stays until it was read, and a short look away ends no visit', async ({ company, page }) => {
  await company.open()
  const night = await back(page, 10 * HOUR_MS)
  await expect(page.locator('#read')).toContainText('Read at')
  await back(page, HOUR_MS / 4)
  const asked = async (open: () => Promise<unknown>) => {
    const [request] = await Promise.all([page.waitForRequest((one) => one.url().includes('/page.day?')), open()])
    await expect(page.locator('#missed h2')).toBeVisible()
    return new URL(request.url()).searchParams.get('since')
  }
  const from = (left: string) => left.replace(/\.\d+Z$/, '+00:00')
  expect(await asked(() => page.getByRole('link', { name: 'Missed' }).click())).toBe(from(night))
  expect(await asked(() => back(page, 60_000))).toBe(from(night))
  // Read up to now, the next visit goes on from here.
  const now = Date.now()
  const since = await asked(() => back(page, HOUR_MS / 4))
  expect(Math.abs(Date.parse(since!) - now)).toBeLessThan(10_000)
  const cut = '2026-05-04T08:00:00+00:00'
  company.answers['page.day']!.next = cut
  await page.getByRole('button', { name: 'Read again' }).click()
  await expect(page.locator('#missed')).toContainText('is left out')
  expect(await asked(() => back(page, HOUR_MS / 4))).toBe(cut)
})

/** Break: read the first answer alone, or ask on without an end. */
test('a long absence is read on, to an end', async ({ company, page }) => {
  await company.open('/#missed')
  company.answers['page.day']!.next = '2026-05-04T08:00:00+00:00'
  company.reads()
  await back(page, HOUR_MS)
  await expect(page.locator('#missed')).toContainText('is left out')
  expect(company.reads().filter((route) => route === 'page.day')).toHaveLength(5)
})

/** Break: read once a visit alone, or draw the list anew with each answer. */
test('the list is read again up to now, and an answer that changes none of it leaves it as it stands', async ({
  company,
  page,
}) => {
  await company.open('/#missed')
  await back(page, HOUR_MS)
  const view = page.locator('#missed')
  await expect(view.getByRole('heading')).toContainText('4 tasks changed')
  const first = await view.locator('li').first().elementHandle()
  company.answers['page.waits']!.hidden = 2
  company.move('waits')
  await expect(page.locator('#count')).toContainText('2 of them kept off this page; ask in the chat')
  expect(await first!.evaluate((row) => row.isConnected)).toBe(true)
  const later: Happened = { at: '2026-05-04T08:00:00+00:00', task: 'T-0007', by: null, kind: 'created' }
  company.answers['page.day']!.events.push(later)
  await view.getByRole('button', { name: 'Read again' }).click()
  await expect(view.getByRole('heading')).toContainText('5 tasks changed')
})
