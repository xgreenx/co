import type { Page } from '@playwright/test'
import type { TestRuns } from '../answers.js'
import { type Company, expect, test } from './open.js'

test.use({ timezoneId: 'UTC' })

const view = (page: Page) => page.getByRole('region', { name: 'Test runs' })
/** The line that names `text`. */
const line = (page: Page, text: string | RegExp) => view(page).getByRole('listitem').filter({ hasText: text })
/** Has the company answer `change` in place of what the sample says. */
const says = (company: Company, change: Partial<TestRuns>) => Object.assign(company.answers['page.runs']!, change)

test.beforeEach(({ page }) => page.clock.install({ time: '2026-05-04T10:20:00Z' }))

// Breaks: call a check that waits a running one; draw a bar past the last read of GitHub; count a request whose merge
// waits for nothing; or put the runs in the order of their numbers alone.
test('it tells what goes, what waits, and how the last ones ended', async ({ company, page }, info) => {
  await company.open('/#runs')
  await expect(view(page).getByRole('heading').first()).toHaveText('2 test runs are going, 2 wait')
  await expect(view(page).getByRole('heading', { level: 3 })).toHaveText(['On GitHub', 'On this Mac', 'Ended', 'Holds nothing up'])
  const request = line(page, 'Show three buses at each stop')
  await expect(request.getByRole('link')).toHaveAttribute('href', 'https://github.com/acme/app/pull/7')
  await expect(request.getByRole('paragraph')).toHaveText([
    'Show three buses at each stop',
    'dev-1 · Bus times',
    /^Tests on Linux\s*runs 4 min, read 10:18$/,
    /^The shop's pages\s*waits 4 min, read 10:18$/,
    'Passed: Lints',
  ])
  const [bar, ran] = [request.locator('.time').first(), request.locator('.ran')]
  const [whole, known] = [(await bar.boundingBox())!, (await ran.boundingBox())!]
  expect(known.x + known.width).toBeLessThan(whole.x + whole.width - 2)
  const queue = view(page).getByRole('list').nth(1).getByRole('listitem')
  await expect(queue).toHaveText([/dev-1\s*runs 15 min/, /dev-1\s*next, waits 8 min.*Goes first: The shop is down/, /rev-1\s*number 2, waits 12 min/])
  const ended = view(page).getByRole('list').nth(2).getByRole('listitem')
  await expect(ended).toHaveText([/Failed after 6 min, 09:51/, /Passed in 3 min, 09:44/, /Failed after 5 min, 09:36/, /Didn’t run, 09:20/, /Passed in 2 min, 09:12/])
  await expect(line(page, 'Seeds by weight')).toContainText('Tests on a Mac waits 15 min, read 10:16')
  expect(await page.evaluate(() => document.documentElement.scrollWidth > innerWidth)).toBe(false)
  await page.screenshot({ path: info.outputPath('runs.png'), fullPage: true })
})

// Break: write the task or the command that the answer left out, or a time at the right edge of a phone.
test('a run for a hidden task says only that it goes, and the button covers no time', async ({ company, page }) => {
  const { here } = company.answers['page.runs']!
  says(company, { here: here!.map((run, n) => ({ ...run, what: n === here!.length - 1 ? { ...run.what!, holds: false, command: null } : null })) })
  await company.open('/#runs')
  await expect(view(page).getByRole('list').nth(1).getByRole('listitem').first()).toHaveText(/dev-1\s*runs 15 min\s*for a task that is kept off this page$/)
  await expect(line(page, 'a command kept off this page')).toHaveCount(1)
  const button = (await page.locator('.needs-me').boundingBox())!
  const times = view(page).locator('.runs, .waits, .ends')
  for (const time of await times.all()) {
    const box = (await time.boundingBox())!
    expect(box.x + box.width <= button.x || box.y >= button.y + button.height).toBe(true)
  }
})

// Breaks: forget that the older ends are open when a new answer comes; ask once alone, or on a timer; or let the times
// stand.
test('it is told of a change, keeps the older ends open, and its times go on', async ({ company, page }) => {
  await company.open('/#runs')
  await view(page).getByText('Earlier').click()
  const older = line(page, 'GitHub had the answer, 08:58')
  await expect(older).toBeVisible()
  says(company, { requests: [] })
  await page.clock.runFor(60_000)
  await expect(line(page, 'dev-1').first()).toBeVisible()
  await expect(line(page, /runs 16 min/)).toHaveCount(1)
  await expect(view(page).getByRole('heading').first()).toHaveText('2 test runs are going, 2 wait')
  company.move('runs')
  await expect(view(page).getByRole('heading').first()).toHaveText('1 test run is going, 2 wait')
  await expect(older).toBeVisible()
})

// Break: say nothing of a queue that does not read, or of no run at all.
test('it says that nothing runs', async ({ company, page }) => {
  says(company, { requests: [], here: null })
  await company.open('/#runs')
  await expect(view(page).getByRole('heading')).toHaveText(['No test is running'])
  await expect(view(page)).toContainText('This Mac’s own queue has no answer now.')
})
