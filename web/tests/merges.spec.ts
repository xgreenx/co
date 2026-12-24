import type { Page } from '@playwright/test'
import type { Merges } from '../answers.js'
import { type Company, expect, test } from './open.js'

const view = (page: Page) => page.getByRole('region', { name: 'Merges' })
const button = (page: Page, name: string) => view(page).getByRole('button', { name })
/** Has the company answer `change` in place of what the sample says. */
const says = (company: Company, change: Partial<Merges>) => Object.assign(company.answers['page.merges']!, change)
const at = '2026-05-04T09:00:00Z'

test('it says how merging by itself stands and what is on hold', async ({ company, page }, info) => {
  says(company, { hidden: 1 })
  await company.open('/#merges')
  await expect(view(page).getByRole('heading').first()).toHaveText('Complete requests merge by themselves')
  await expect(view(page)).toContainText('Checks passed, every review in, nothing on hold.')
  await expect(view(page)).toContainText('It works for site.')
  await expect(view(page)).toContainText('lead-1 turned it on, ')
  await expect(view(page).getByRole('heading', { name: 'On hold: 3' })).toBeVisible()
  const held = view(page).getByRole('listitem').first()
  await expect(held.getByRole('link', { name: 'Print the menu for summer' })).toHaveAttribute('href', 'https://github.com/acme/site/pull/31')
  await expect(held).toContainText('The menu shows last year\'s prices.')
  await expect(held).toContainText('31 of site, held by dev-1 since ')
  await expect(view(page)).toContainText('1 of them kept off this page')
  await expect(view(page).getByRole('heading', { name: 'Merges by itself, last 7 days' })).toBeVisible()
  const merged = view(page).getByRole('listitem').filter({ hasText: 'Merged ' })
  await expect(merged).toContainText(' by acme-merger as 5555555.')
  await expect(merged.getByRole('link', { name: '5555555' })).toHaveAttribute('href', `https://github.com/acme/site/commit/${'5'.repeat(40)}`)
  await expect(merged).toContainText('28 of site, approved by rev-1 and lead-1')
  await expect(view(page)).toContainText('Didn’t merge, ')
  await expect(view(page)).toContainText('GitHub asks for one more approval.')
  expect(await page.evaluate(() => document.documentElement.scrollWidth > innerWidth)).toBe(false)
  await page.screenshot({ path: info.outputPath('merges.png'), fullPage: true })
})

// Breaks: draw the list once the titles are there; drop a title when the next read fails; or leave a request without a
// title without a link.
test('the list never waits for the titles, and keeps them when a read fails', async ({ company, page }) => {
  const told = Promise.withResolvers<void>()
  company.held['page.merge_titles'] = told.promise
  await company.open('/#merges')
  const held = view(page).getByRole('listitem').first()
  await expect(held.getByRole('link', { name: 'Pull request 31 of site' })).toBeVisible()
  await expect(held).toContainText('Held by dev-1 since ')
  told.resolve()
  const titled = view(page).getByRole('link', { name: 'Print the menu for summer' })
  await expect(titled).toBeVisible()
  await expect(view(page).getByRole('link', { name: 'Pull request 34 of site' })).toBeVisible()
  delete company.answers['page.merge_titles']
  says(company, { hidden: 1 })
  const failed = page.waitForResponse('**/answers/page.merge_titles')
  company.move('waits')
  expect((await failed).status()).toBe(503)
  await expect(view(page).getByRole('heading', { name: 'On hold: 3' })).toBeVisible()
  await expect(titled).toBeVisible()
})

// Break: keep the titles whatever the page forgets.
test('a title goes once what may be shown has changed', async ({ company, page }) => {
  await company.open('/#merges')
  const titled = view(page).getByRole('link', { name: 'Print the menu for summer' })
  await expect(titled).toBeVisible()
  delete company.answers['page.merge_titles']
  company.move('unnamed')
  await expect(view(page).getByRole('link', { name: 'Pull request 31 of site' })).toBeVisible()
  await expect(titled).toHaveCount(0)
})

// Break: keep a gap only below a text or a list, and two headings stick together.
test('the list of merges stands apart, and counts what it leaves out', async ({ company, page }) => {
  says(company, { holds: [], merged_more: 3 })
  await company.open('/#merges')
  await expect(view(page)).toContainText('3 more merged; ask in the chat.')
  const above = await view(page).getByRole('heading', { name: 'Nothing is on hold' }).boundingBox()
  const below = await view(page).getByRole('heading', { name: 'Merges by itself, last 7 days' }).boundingBox()
  expect(below!.y - above!.y - above!.height).toBeGreaterThan(20)
})

// Break: head an empty list.
test('where nothing merged by itself it says nothing of it', async ({ company, page }) => {
  says(company, { merged: [] })
  await company.open('/#merges')
  await expect(view(page).getByRole('heading', { name: 'On hold: 2' })).toBeVisible()
  await expect(view(page)).not.toContainText('Merges by itself')
  says(company, { merged_hidden: 2 })
  company.move('waits')
  await expect(view(page)).toContainText('2 more kept off this page')
})

// Break: say who switched it only while it is on.
test('while it is off it says who ended it, or that nobody ever began', async ({ company, page }) => {
  const off = (by: NonNullable<Merges['switched']>['by']) => ({ switched: { to: 'off' as const, by, at } })
  says(company, off('owner'))
  await company.open('/#merges')
  await expect(view(page).getByRole('heading').first()).toHaveText('Requests don’t merge by themselves')
  await expect(view(page)).toContainText('You turned it off, ')
  await expect(view(page)).not.toContainText('Somebody merges each one.')
  says(company, off({ co: { owner: 'acme', repo: 'site', number: 31 } }))
  company.move('waits')
  await expect(view(page)).toContainText('co turned it off itself, ')
  const ended = view(page).getByText('a merge didn’t end as it was started').getByRole('link')
  await expect(ended).toHaveAttribute('href', 'https://github.com/acme/site/pull/31')
  says(company, off({ co: null }))
  company.move('waits')
  await expect(view(page)).toContainText('as it was started, one that is kept off this page.')
  says(company, { switched: null })
  company.move('waits')
  await expect(view(page)).toContainText('Somebody merges each one.')
})

// Breaks: hide the button that ends it with the settings; or show the one that begins it where it would do nothing.
test('it can end whatever the settings say, and begins only where a repository is set up', async ({ company, page }) => {
  says(company, { repos: null })
  await company.open('/#merges')
  await expect(view(page)).toContainText('Which repositories it works for can’t be read now.')
  await expect(button(page, 'Turn it off')).toBeEnabled()
  says(company, { switched: null, repos: [] })
  company.move('waits')
  await expect(view(page)).toContainText('No repository is set up for it.')
  await expect(view(page).getByRole('button')).toHaveCount(0)
})

// Break: send the press that begins it without the passkey's word.
test('a press acts at once, and only the one that begins it asks for the passkey', async ({ company, page }) => {
  company.press = (sent) => {
    if (sent.send !== 'self_merge') return
    says(company, { switched: { to: sent.switch, by: 'owner', at } })
    return { self_merge: sent.switch }
  }
  await company.open('/#merges')
  await button(page, 'Turn it off').click()
  await expect(view(page)).toContainText('You turned it off, ')
  await expect.poll(() => company.challenged).toEqual([{ send: 'self_merge', switch: 'on' }])
  await button(page, 'Turn it on').click()
  await expect(view(page)).toContainText('You turned it on, ')
  expect(company.sent).toEqual([{ send: 'self_merge', switch: 'off' }, { send: 'self_merge', switch: 'on' }])

  company.press = () => ({ refused: 'it did not switch' })
  await button(page, 'Turn it off').click()
  await expect(view(page)).toContainText('Nothing changed: it did not switch')
  await expect(button(page, 'Turn it off')).toBeEnabled()
})

// Break: keep the line until the next press.
test('what it says of a press goes once the switch moved', async ({ company, page }) => {
  company.press = () => ({ refused: 'it did not switch' })
  await company.open('/#merges')
  await button(page, 'Turn it off').click()
  await expect(view(page)).toContainText('Nothing changed: ')
  company.move('waits')
  await expect(view(page)).toContainText('Nothing changed: ')
  says(company, { switched: { to: 'off', by: 'owner', at } })
  company.move('waits')
  await expect(view(page)).toContainText('You turned it off, ')
  await expect(view(page)).not.toContainText('Nothing changed: ')
})

// Break: leave the bar where it stands, and the open view's name is cut on a machine with wide letters.
test('the bar shows the whole name of the open view with wide letters too', async ({ company, page }) => {
  await page.addInitScript(() => {
    const wide = new CSSStyleSheet()
    wide.replaceSync('.switch a { letter-spacing: 0.1em; }')
    document.adoptedStyleSheets = [wide]
  })
  await company.open('/#merges')
  await expect(view(page).getByRole('heading').first()).toBeVisible()
  await expect(page.locator('#to-merges')).toBeInViewport({ ratio: 1 })
})
