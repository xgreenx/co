// Reads that get no answer, or a late one: each ends, says so, and goes out again by itself.

import type { Page } from '@playwright/test'
import { expect, test } from './open.js'

const garden = /^Garden shop/
const lost = (page: Page) => page.locator('#lost')
const never = new Promise<void>(() => {})

/** Has a read that hangs end after a second; the longer waits stay as they are. */
const hurry = (page: Page) =>
  page.addInitScript(() => {
    const within = AbortSignal.timeout.bind(AbortSignal)
    AbortSignal.timeout = (ms) => within(ms === 15_000 ? 1_000 : ms)
  })

// Break: give a read no end, and the page says "Reading the tasks…" for good; or let it not ask again, and it stays without them.
test('a read that hangs ends, says so, and is made again by itself', async ({ company, page }) => {
  await hurry(page)
  company.held['page.tasks'] = never
  await company.open()
  await expect(page.locator('#shape')).toContainText('The tasks have no answer now.')
  await expect(page.locator('#needs')).not.toBeEmpty()
  delete company.held['page.tasks']
  await expect(page.getByRole('button', { name: garden })).toBeVisible({ timeout: 10_000 })
  await expect(lost(page)).toBeEmpty()
})

// Break: await all parts together, and what waits stays as it was until the tasks end; or wait for the names, and nothing is drawn.
test('a read that hangs holds no other back', async ({ company, page }) => {
  company.held['page.look'] = never
  company.held['page.members'] = never
  await company.open()
  await expect(page.getByRole('button', { name: garden })).toBeVisible()
  const waits = company.answers['page.waits']
  if (!waits) throw new Error('nothing waits')
  waits.items = []
  waits.blockers = []
  waits.hidden = 0
  company.move('waits')
  await expect(page.locator('#needs')).toBeHidden()
})

// Break: put an empty answer in place of what was read, and the tasks go away with one that failed.
test('what was read stays without an answer, and the page says so', async ({ company, page }) => {
  await company.open()
  await expect(page.getByRole('button', { name: garden })).toBeVisible()
  const tasks = company.answers['page.tasks']
  delete company.answers['page.tasks']
  company.move('prs')
  await expect(lost(page)).toHaveText('No answer for the tasks. Shown as before; asking again.', { timeout: 15_000 })
  await expect(lost(page)).toBeInViewport({ ratio: 1 })
  await expect(page.getByRole('button', { name: garden })).toBeVisible()
  company.answers['page.tasks'] = tasks
  await expect(lost(page)).toBeEmpty({ timeout: 10_000 })
})

// Break: begin a read anew at each change, and one that hangs never ends while the company works on.
test('a change does not begin a read on its way anew, and is read after it', async ({ company, page }) => {
  await company.open()
  await expect(page.locator('#read')).toContainText('Read at')
  company.reads()
  const late = Promise.withResolvers<void>()
  company.held['page.members'] = late.promise
  const asked: string[] = []
  const members = () => (asked.push(...company.reads()), asked.filter((name) => name === 'page.members').length)
  company.move('staff')
  await expect.poll(members).toBe(1)
  for (const waits of [1, 2]) {
    company.move('staff', 'waits')
    await expect.poll(() => (members(), asked.filter((name) => name === 'page.waits').length)).toBe(waits)
  }
  expect(members()).toBe(1)
  late.resolve()
  await expect.poll(members).toBe(2)
})

// Break: tell of each read that failed, whatever stands open, and a view that was left still speaks.
test('a view that was left says nothing of its read', async ({ company, page }) => {
  await company.open('/#notes')
  await expect(page.locator('#notes li').first()).toBeVisible()
  delete company.answers['page.notes']
  company.move('store')
  await expect(lost(page)).toContainText('the notes')
  await page.evaluate(() => { location.hash = '#' })
  await expect(lost(page)).toBeEmpty()
})

// Break: give the card's reads no end, and it says "Reading the history…" for good.
test('the history on a card ends its read and makes it again', async ({ company, page }) => {
  await hurry(page)
  company.held['page.history'] = never
  await company.open('/#task/T-0001')
  const card = page.getByRole('dialog')
  await page.getByRole('button', { name: 'Open Status' }).click({ position: { x: 20, y: 12 } })
  await expect(card).toContainText('The history has no answer now.')
  delete company.held['page.history']
  await expect(card).not.toContainText('The history has no answer now.', { timeout: 10_000 })
  await expect(card.locator('.past li').first()).toBeVisible()
})

// Break: keep the marks of a read that the hidden page broke off, and the change is not read when the page is back.
test('a read that a hidden page broke off is made when it is back', async ({ company, page }) => {
  await company.open()
  await expect(page.locator('#read')).toContainText('Read at')
  const hide = (hidden: boolean) =>
    page.evaluate((hidden) => {
      Object.defineProperty(document, 'hidden', { value: hidden, configurable: true })
      document.dispatchEvent(new Event('visibilitychange'))
    }, hidden)
  company.held['page.waits'] = never
  company.reads()
  company.move('waits')
  await expect.poll(() => company.reads()).toContain('page.waits')
  await hide(true)
  delete company.held['page.waits']
  await hide(false)
  await expect.poll(() => company.reads()).toContain('page.waits')
})

// Break: leave the words out, and a phone shows an old page as if it were new.
test('the page says when it has no connection', async ({ company, page }) => {
  await company.open()
  await expect(page.locator('#read')).toContainText('Read at')
  await page.route('**/answers/page.follow*', (route) => route.abort())
  company.move('staff')
  await expect(lost(page)).toHaveText('No connection. Trying again.')
  await expect(page.getByRole('button', { name: garden })).toBeVisible()
  await page.unroute('**/answers/page.follow*')
  await expect(lost(page)).toBeEmpty({ timeout: 10_000 })
})
