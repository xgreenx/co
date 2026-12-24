import { expect, test } from './open.js'

test('all that waits stands on one page, and the first is open in full', async ({ company, page }, info) => {
  await company.open()
  await page.getByRole('link', { name: 'Waits on you' }).click()
  const list = page.getByRole('region', { name: 'Waits on you' })
  await expect(list.locator('summary')).toHaveText([
    'Offer delivery on Sundays?Garden shop',
    'Merge the calendarGarden shop',
    'Order new paper',
    'Which town comes second?Bus times',
  ])
  const open = list.locator('details[open]')
  await expect(open).toHaveCount(1)
  for (const text of [
    'One in five orders asks for a Sunday.',
    'It costs one more driver and brings more than that.',
    'The calendar opens Sundays from June.',
    'Sunday stays grey in the calendar.',
    'Close Sundays again; orders already placed are still driven.',
    'Garden shop, dev-1.',
    'Asked by lead-1 on',
    'An answer helps: before June',
  ])
    await expect(open).toContainText(text)
  await expect(list).toContainText('1 more waits whose words are not shown here.')
  await page.screenshot({ path: info.outputPath('waits.png'), fullPage: true })
  await page.goBack()
  await expect(page.getByRole('region', { name: 'Tasks' })).toBeVisible()
  await expect(list).toBeHidden()
})

/** Break: leave out what the answer ends, or what that decision kept for the owner. */
test('an answer that ends a decision says which', async ({ company, page }) => {
  const [asked] = company.answers['page.waits']!.items
  const [first, second] = asked.details!.choices
  first.ends = { decision: { id: 'P-0007', settles: 'No delivery on Sundays.', keeps: 'each new delivery day' } }
  second.ends = 'earlier'
  await company.open('/#waits')
  const open = page.locator('#waits details[open]')
  await expect(open).toContainText('This ends P-0007: No delivery on Sundays.')
  await expect(open).toContainText('This ends an earlier decision.')
  await expect(open.getByText('This ends')).toHaveCount(2)
  await expect(open.getByText('no longer keeps')).toHaveText(['P-0007 then no longer keeps this for you: each new delivery day'])
})

/** Break: leave out why it came to the owner. */
test('a question that is the owner\'s to decide says why', async ({ company, page }) => {
  const [first, second] = company.answers['page.waits']!.items.filter(({ details }) => details)
  first.details!.his = { decision: { id: 'P-0007', keeps: 'each new delivery day' } }
  second.details!.his = { topic: 'deploy' }
  await company.open('/#waits')
  const list = page.getByRole('region', { name: 'Waits on you' })
  await expect(list.getByText('P-0007 keeps this for you: each new delivery day')).toBeVisible()
  await list.getByText(second.what).click()
  await expect(list.getByText('You decide on deploy.')).toBeVisible()
})

/** Break: leave out whose act it is. */
test('an act that is the owner\'s to do says what it is', async ({ company, page }) => {
  const [first] = company.answers['page.waits']!.items.filter(({ details }) => details)
  first.details!.his = { act: 'merge a change of the contracts' }
  await company.open('/#waits')
  const list = page.getByRole('region', { name: 'Waits on you' })
  await expect(list.getByText('This is yours to do: merge a change of the contracts')).toBeVisible()
})

/** Break: put what is answered last. */
test('what is answered keeps its words and its place, and waits no more', async ({ company, page }, info) => {
  const [asked] = company.answers['page.waits']!.items
  asked.answered = { at: '2026-05-04T10:00:00Z', words: 'Yes, from June.' }
  await company.open()
  await expect(page.locator('#count')).toHaveText(/^4things? wait/)
  await page.getByRole('link', { name: 'Waits on you' }).click()
  const list = page.getByRole('region', { name: 'Waits on you' })
  await expect(list.locator('details.ask > summary').first()).toHaveText('Offer delivery on Sundays?Garden shop · answered')
  // The first that is open is the one to read.
  await expect(list.locator('details.ask').nth(1)).toHaveAttribute('open')
  await list.getByText('Offer delivery on Sundays?').click()
  await expect(list.locator('details[open]')).toContainText('“Yes, from June.”')
  await expect(list.locator('details[open]').getByRole('button', { name: 'Change it' })).toBeVisible()
  await page.screenshot({ path: info.outputPath('answered.png'), fullPage: true })
  // Written anew, it waits again.
  delete asked.answered
  await page.reload()
  await expect(page.locator('#count')).toHaveText(/^5/)
})

test('what could not be read is said, and a question without advice says so', async ({ company, page }) => {
  const waits = company.answers['page.waits']!
  waits.unread = 2
  waits.blockers[0].recommend = null
  await company.open('/#waits/T-0002-B1')
  const list = page.getByRole('region', { name: 'Waits on you' })
  await expect(list).toContainText('1 more waits whose words are not shown here. 2 tasks can’t be read, so more may wait.')
  await expect(list.locator('details[open]')).toContainText('Nobody advises an answer')
  await expect(list.locator('details[open]')).toContainText('Asked by dev-1 on')
})

test('one opens at a time, and its steps link to GitHub alone', async ({ company, page }) => {
  company.answers['page.waits']!.items[1].stand = null
  company.answers['page.waits']!.items[1].details!.act.push('Not https://github.com.evil.example/acme')
  await company.open('/#waits')
  await page.getByText('Merge the calendar').click()
  const open = page.locator('#waits details[open]')
  await expect(open).toHaveCount(1)
  await expect(open.getByRole('link')).toHaveText(['acme/site/pull/12', 'Merge acme/site/pull/12'])
  for (const link of await open.getByRole('link').all())
    await expect(link).toHaveAttribute('href', 'https://github.com/acme/site/pull/12')
})

test('a link opens the page that its words name', async ({ company, page }) => {
  company.answers['page.waits']!.items[0].details!.act = [
    'https://github.com/acme/site/pull/12/../../../other/site/pull/12',
    'https://github.com/acme/site/pull/12/%2e%2e/13',
    'https://github.com/acme/site\\\\pull',
  ]
  await company.open('/#waits/1')
  const open = page.locator('#waits details[open]')
  await expect(open).toContainText('/../../../other/site/pull/12')
  await expect(open.getByRole('link')).toHaveCount(0)
})

test('marks around an address are not part of it', async ({ company, page }) => {
  const address = 'https://github.com/acme/site/pull/12'
  company.answers['page.waits']!.items[0].details!.act = [
    `Read \`${address}\`.`,
    `Open "${address}", then **${address}**`,
    `See [this](${address}): is it \u201c${address}\u201d?`,
  ]
  await company.open('/#waits/1')
  const links = page.locator('#waits details[open]').getByRole('link')
  await expect(links).toHaveText(Array(5).fill('acme/site/pull/12'))
  for (const link of await links.all()) await expect(link).toHaveAttribute('href', address)
})

test('an address with a question opens it', async ({ company, page }) => {
  await company.open('/#waits/T-0002-B1')
  await expect(page.locator('#waits details[open]')).toContainText('We advise: the one by the sea')
})

test('an answered question leaves, and the open one and its focus stay', async ({ company, page }) => {
  await company.open('/#waits/2')
  const button = page.locator('#waits').getByRole('button', { name: 'Merge' })
  await button.focus()
  await expect(page.locator('#read')).toContainText('Read at')
  company.answers['page.waits']!.items.shift()
  company.move('waits')
  await expect(page.locator('#waits details')).toHaveCount(3)
  await expect(button).toBeFocused()
})

test('a link that leads elsewhere now is drawn anew', async ({ company, page }) => {
  const [, item] = company.answers['page.waits']!.items
  item.link = undefined
  item.details!.act = ['Approve https://github.com/acme/site/actions/runs/5']
  await company.open('/#waits/2')
  const link = page.locator('#waits details[open]').getByRole('link')
  await expect(link).toHaveText('acme/site/actions/runs/5')
  await expect(page.locator('#read')).toContainText('Read at')
  item.details!.act = ['Approve https://github.com/acme/site/actions/runs/6']
  company.move('waits')
  await expect(link).toHaveAttribute('href', 'https://github.com/acme/site/actions/runs/6')
})

test('what is put off lies closed below, in no count, and comes back by itself', async ({ company, page }, info) => {
  await page.clock.install({ time: '2026-05-04T12:00:00Z' })
  const waits = company.answers['page.waits']!
  const [sundays, , paper] = waits.items
  waits.items.splice(2, 1)
  waits.items.shift()
  waits.later = [
    { ...paper, until: '2026-05-04T14:00:00Z' },
    { ...sundays, until: '2026-05-05T09:00:00Z' },
  ]
  await company.open('/#waits')
  const list = page.locator('#waits')
  const later = list.locator('.later')
  await expect(page.locator('#count')).toContainText('3things wait on you')
  await expect(list.locator('.ask')).toHaveCount(2)
  await expect(later.locator('summary')).toHaveText(/^2 put off, the next comes back at \d\d:00$/)
  await expect(later.getByText('Order new paper')).toBeHidden()
  await later.locator('summary').click()
  await expect(later.locator('li strong')).toHaveText(['Order new paper', 'Offer delivery on Sundays?'])
  await page.screenshot({ path: info.outputPath('later.png'), fullPage: true })

  waits.items.push(paper)
  waits.later.shift()
  await page.clock.runFor(2 * 60 * 60_000)
  await expect(page.locator('#count')).toContainText('4things wait on you')
  await expect(later.locator('summary')).toHaveText(/^1 put off/)
  await expect(later).toHaveAttribute('open', '')
})

// Break: take `scroll-margin-top` away from the views, and the browser goes to the list, past the head of the page.
test('the view that an address names is opened with the head of the page', async ({ company, page }) => {
  await company.open('/#waits/1')
  await expect(page.locator('#waits details').first()).toBeVisible()
  await page.evaluate(() => { location.hash = 'waits' })
  await expect.poll(() => page.url()).toMatch(/#waits$/)
  expect(await page.evaluate(() => scrollY)).toBe(0)
})
