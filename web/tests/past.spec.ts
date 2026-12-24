import type { Page } from '@playwright/test'
import { expect, stopAt, test } from './open.js'

const past = (page: Page) => page.locator('#card .page .past')
const status = (page: Page) => page.getByRole('button', { name: 'Open Status' }).click({ position: { x: 20, y: 12 } })

// Breaks: read the history when the card opens; or forget the parts that stand when an earlier one comes.
test('the page of the status ends with what was done, a part at a time', async ({ company, page }, info) => {
  const newest = company.answers['page.history']!
  const place = newest.entries.at(-1)!.place
  newest.next = place
  await company.open('/#task/T-0001')
  await expect(page.locator('#card .status .road')).toBeVisible()
  expect(company.reads()).not.toContain('page.history')
  await status(page)
  const lines = past(page).locator('li')
  await expect(lines).toHaveText([
    'acme/site/pull/12merged4 May',
    'Put the new basket on the site?asked of you: you approved it4 May',
    'Seeds are sold by weight.you decided4 May',
  ])
  await expect(past(page).getByRole('link')).toHaveAttribute('href', 'https://github.com/acme/site/pull/12')
  await expect(past(page)).toContainText('1 more not shown here.')
  await past(page).scrollIntoViewIfNeeded()
  await page.screenshot({ path: info.outputPath('past.png') })
  company.answers['page.history'] = {
    entries: [{ place: '2026-05-02/1', day: '2026-05-02', at: null, kind: 'asked', n: 2, text: null, ended: { how: 'ran', conclusion: 'failure' } }],
    next: null,
    hidden: 0,
  }
  await past(page).getByRole('button', { name: 'Earlier' }).click()
  await expect(lines).toHaveCount(4)
  await expect(lines.last()).toHaveText('Item 2, not shown hereasked of you: its run ended: failure2 May')
  expect(new URLSearchParams(company.queries['page.history']).get('before')).toBe(place)
  await expect(past(page).getByRole('button', { name: 'Earlier' })).toBeHidden()
})

// Break: keep what was read of the task before.
test('a history that does not come says so, shows none of another task, and is read again', async ({ company, page }) => {
  await page.clock.install({ time: '2026-05-04T12:00:00Z' })
  await company.open('/#task/T-0001')
  await status(page)
  await expect(past(page).locator('li')).toHaveCount(3)
  const { ['page.history']: before } = company.answers
  delete company.answers['page.history']
  await page.evaluate(() => { location.hash = '#task/T-0002' })
  await expect(page.locator('#card')).toContainText('Bus times')
  await status(page)
  await expect(past(page)).toContainText('The history has no answer now.')
  // Else the page reads it again by itself, and the button is gone before the press.
  await stopAt(page, '2026-05-04T12:01:00Z', 'page.history')
  await expect(past(page)).toContainText('The history has no answer now.')
  await expect(past(page).locator('li')).toHaveCount(0)
  company.answers['page.history'] = before
  await past(page).getByRole('button', { name: 'Read again' }).click()
  await expect(past(page).locator('li')).toHaveCount(3)
})
