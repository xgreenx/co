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
    'Calendar of Garden shop, dev-1.',
    'An answer helps: before June',
  ])
    await expect(open).toContainText(text)
  await expect(list).toContainText('1 more waits whose words are not shown here.')
  await page.screenshot({ path: info.outputPath('waits.png'), fullPage: true })
  await page.goBack()
  await expect(page.getByRole('region', { name: 'Tasks' })).toBeVisible()
  await expect(list).toBeHidden()
})

test('one opens at a time, and its steps link to GitHub alone', async ({ company, page }) => {
  company.answers['page.waits']!.items[1].details!.act.push('Not https://github.com.evil.example/acme')
  await company.open('/#waits')
  await page.getByText('Merge the calendar').click()
  const open = page.locator('#waits details[open]')
  await expect(open).toHaveCount(1)
  await expect(open.getByRole('link')).toHaveText(['Pull request 12 of site'])
  await expect(open.getByRole('link')).toHaveAttribute('href', 'https://github.com/acme/site/pull/12')
})

test('an address with a question opens it', async ({ company, page }) => {
  await company.open('/#waits/T-0002-B1')
  await expect(page.locator('#waits details[open]')).toContainText('We advise: the one by the sea')
})

test('an answered question leaves, and the open one and its focus stay', async ({ company, page }) => {
  await company.open('/#waits/2')
  const link = page.locator('#waits').getByRole('link', { name: 'Pull request 12 of site' })
  await link.focus()
  await expect(page.locator('#read')).toContainText('Read at')
  company.answers['page.waits']!.items.shift()
  company.move('waits')
  await expect(page.locator('#waits details')).toHaveCount(3)
  await expect(link).toBeFocused()
})

test('on a phone the first question lies over the tasks and leads to its details', async ({ company, page, isMobile }) => {
  test.skip(!isMobile, 'a laptop shows the count instead')
  await company.open()
  await page.locator('#first').click()
  await expect(page.locator('#waits details[open]')).toContainText('One in five orders asks for a Sunday.')
})
