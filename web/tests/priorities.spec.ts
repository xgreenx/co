import { expect, test } from './open.js'

test('each task stands on its orbit, and another one shows who would switch', async ({ company, page }, info) => {
  await company.open('/#priorities')
  const orbit = (name: string) => page.locator('#priorities section').filter({ hasText: new RegExp(`^${name} \\d`) })
  await expect(orbit('Now').locator('.name')).toHaveText(['Garden shop', 'Bus times'])
  await expect(orbit('Next').locator('.name')).toHaveText(['Recipe book'])
  await expect(orbit('Later').locator('.name')).toHaveText(['Old maps'])
  await expect(orbit('Not placed yet').locator('.name')).toHaveText(['Choir plan'])
  await expect(orbit('Later')).toContainText('nobody on it')

  const sent: string[] = []
  page.on('request', (request) => sent.push(request.url()))
  const choice = page.getByRole('combobox', { name: 'Orbit of Garden shop' })
  await choice.focus()
  await choice.selectOption('Next')
  await expect(orbit('Next').locator('.name')).toHaveText(['Recipe book', 'Garden shop'])
  await expect(choice).toBeFocused()
  const follows = page.locator('#priorities aside')
  await expect(follows).toContainText('Garden shop to Next')
  await expect(follows.locator('li')).toHaveText(['rev-1 to Bus times'])
  const wider = await page.evaluate(() => document.documentElement.scrollWidth > innerWidth)
  expect(wider).toBe(false)
  await page.screenshot({ path: info.outputPath('priorities.png'), fullPage: true })

  await page.getByRole('combobox', { name: 'Orbit of Old maps' }).selectOption('Now')
  await follows.getByRole('button', { name: 'Undo all' }).click()
  await expect(orbit('Now').locator('.name')).toHaveText(['Garden shop', 'Bus times'])
  expect(sent).toEqual([])
})

test('a task is unplaced only as long as nobody has placed it', async ({ company, page }) => {
  await company.open('/#priorities')
  const choices = (task: string) => page.getByRole('combobox', { name: `Orbit of ${task}` }).locator('option')
  await expect(choices('Choir plan')).toHaveText(['Not placed yet', 'Now', 'Next', 'Later'])
  await expect(choices('Old maps')).toHaveText(['Now', 'Next', 'Later'])
})

test('an orbit tried stays when the tasks change, and goes with what may no longer be shown', async ({ company, page }) => {
  await company.open('/#priorities')
  await expect(page.locator('#read')).toContainText('Read at')
  const choice = page.getByRole('combobox', { name: 'Orbit of Old maps' })
  await choice.selectOption('Now')
  const undo = page.getByRole('button', { name: 'Undo' })
  await undo.focus()
  company.answers['page.tasks']!.tasks.shift()
  company.move('store')
  const names = page.locator('#priorities .name')
  await expect(names).toHaveText(['Bus times', 'Old maps', 'Recipe book', 'Choir plan'])
  await expect(choice).toHaveValue('now')
  await expect(undo).toBeFocused()
  delete company.answers['page.tasks']
  company.move('unnamed')
  await expect(names).toHaveCount(0)
  await expect(page.locator('#priorities aside')).toHaveText('Undo')
  await expect(undo).toBeHidden()
  await expect(page.locator('#priorities .none')).toHaveText('The tasks have no answer now.')
})

test('a card opens over the priorities, and "back" returns to them', async ({ company, page }) => {
  await company.open('/#priorities')
  await page.locator('#priorities').getByRole('button', { name: 'Garden shop' }).click()
  const card = page.getByRole('dialog', { name: 'Garden shop' })
  await expect(card).toBeVisible()
  await expect(page.locator('#read')).toContainText('Read at')
  company.answers['page.tasks']!.tasks[0].filled = { done: 19, all: 25 }
  company.move('store')
  await expect(card).toContainText('19 of 25 pieces done')
  await expect(page.locator('#priorities')).toBeVisible()
  await page.goBack()
  await expect(page).toHaveURL('http://page.test/#priorities')
  await expect(page.locator('#priorities')).toBeVisible()
})
