import { expect, test } from './open.js'

test('the versions of both networks stand side by side', async ({ company, page }, info) => {
  await company.open()
  await page.getByRole('link', { name: 'Versions' }).click()
  const view = page.getByRole('region', { name: 'Versions' })
  await expect(view.getByRole('heading')).toHaveText('2 of the 4 shown differ, 1 not known')
  await expect(view.locator('tbody tr')).toHaveText([
    'shop1.4.01.4.0',
    /^timetabletestnet is ahead by 2 releasesmay stay so until 1 Jun: the new stops open in June, dev-2 acme\/site\/pull\/92\.2\.02\.0\.0$/,
    'scannernot on mainnet0.1.0none',
    'databasea tag that is no versionnot knownnot known',
  ])
  await expect(view).toContainText('acme/site/actions/runs/7')
  const wider = await page.evaluate(() => document.documentElement.scrollWidth > innerWidth)
  expect(wider).toBe(false)
  await page.screenshot({ path: info.outputPath('versions.png'), fullPage: true })
})

test('versions are read when their view opens, and again while it is open', async ({ company, page }) => {
  await company.open()
  await expect(page.locator('#read')).toContainText('Read at')
  expect(company.reads()).not.toContain('versions.read')
  await page.getByRole('link', { name: 'Versions' }).click()
  await expect(page.locator('#versions table')).toBeVisible()
  expect(company.reads()).toEqual(['versions.read'])
  company.answers['versions.read']!.failed = { why: '/usr/bin/gh run list: no such run' }
  company.move('store')
  await expect(page.locator('#versions')).toContainText('The versions could not be read. These are from 4 May, ')
  await expect(page.locator('#versions')).not.toContainText('gh run')
  await expect(page.locator('#versions table')).toBeVisible()
})

test('one version on both networks is no difference', async ({ company, page }) => {
  const { report } = company.answers['versions.read']!
  report!.images = report!.images.filter(({ state }) => state === 'same')
  await company.open('/#versions')
  await expect(page.locator('#versions h2')).toHaveText('1 shown is the same')
})

test('versions without a report or an answer say so', async ({ company, page }) => {
  company.answers['versions.read'] = { report: null, failed: null }
  await company.open('/#versions')
  await expect(page.locator('#versions')).toHaveText('No report yet.')
  delete company.answers['versions.read']
  await expect(page.locator('#read')).toContainText('Read at')
  company.move('store')
  await expect(page.locator('#versions')).toHaveText('The versions have no answer now.')
})

test.describe('far in the west', () => {
  test.use({ timezoneId: 'America/New_York' })
  test('the last day of a leave is the same day', async ({ company, page }) => {
    await company.open('/#versions')
    await expect(page.locator('#versions')).toContainText('may stay so until 1 Jun')
  })
})

test('versions that take long hold nothing else up, and do not come after the list has changed', async ({ company, page }) => {
  const slow = Promise.withResolvers<void>()
  company.held['versions.read'] = slow.promise
  await company.open('/#versions')
  await expect(page.locator('#read')).toContainText('Read at')
  await expect(page.locator('#versions')).toHaveText('Reading the versions…')
  company.answers['page.waits']!.items.shift()
  company.move('waits')
  await expect(page.locator('#count b')).toHaveText('4')

  const { report } = company.answers['versions.read']!
  report!.images = report!.images.filter(({ name }) => name !== 'scanner')
  company.held = {}
  company.move('unnamed')
  await expect(page.locator('#versions tbody tr')).toHaveCount(3)
  slow.resolve()
  await page.getByRole('link', { name: 'Tasks' }).click()
  await expect(page.locator('#versions tbody tr')).toHaveCount(3)
})
