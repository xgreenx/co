import { expect, test } from './open.js'

test('each role is shown with its setup and its whole prompt', async ({ company, page }, info) => {
  await company.open()
  await page.getByRole('link', { name: 'Roles' }).click()
  const view = page.getByRole('region', { name: 'Roles' })
  await expect(view.getByRole('navigation').getByRole('link')).toHaveText(['Developer3', 'Reviewer1'])
  const role = view.getByRole('article')
  await expect(role).toContainText('Held bydev-1; dev-2, runs an earlier prompt; dev-3')
  await expect(role).toContainText('Modelopus, medium effort')
  await expect(role.getByRole('link')).toHaveAttribute('href', 'https://github.com/acme/site/pull/8')
  await expect(role.getByRole('heading')).toHaveText(['Developer', 'Its prompt, in full', 'How you work', 'When you are done'])
  await expect(role).toContainText('- <b>No markup</b> of yours is drawn.')
  await expect(role.getByText('A part that is not shown here.')).toHaveCount(1)
  await page.screenshot({ path: info.outputPath('roles.png'), fullPage: true })
  await view.getByRole('link', { name: 'Reviewer' }).click()
  await expect(role).toContainText('security, by any of reviewer, auditoracme/site: pay/**, login/**')
  await expect(role).toContainText('Last changenot known')
  await expect(role).not.toContainText('You build the shop.')
  await page.goBack()
  await expect(role).toContainText('You build the shop.')
})

test('the roles are read once, when their view opens', async ({ company, page }) => {
  await company.open()
  await expect(page.locator('#read')).toContainText('Read at')
  expect(company.reads()).not.toContain('page.roles')
  await page.getByRole('link', { name: 'Roles' }).click()
  await expect(page.locator('#roles article')).toContainText('You build the shop.')
  await page.getByRole('link', { name: 'Reviewer' }).click()
  await page.goBack()
  company.answers['page.waits']!.hidden = 2
  company.move('waits')
  await expect(page.locator('#count')).toContainText('2 of them not shown here')
  expect(company.reads().filter((name) => name === 'page.roles')).toHaveLength(1)
})

test('a new answer elsewhere leaves the prompt that is being read', async ({ company, page }) => {
  await company.open('/#roles/developer')
  const text = page.locator('#roles .text').first()
  await expect(text).toHaveText('You build the shop.')
  const node = (await text.elementHandle())!
  company.answers['page.waits']!.hidden = 2
  company.move('waits')
  await expect(page.locator('#count')).toContainText('2 of them not shown here')
  expect(await node.evaluate((one) => one.isConnected)).toBe(true)
})

test('roles without an answer, and a role that is gone, say so', async ({ company, page }) => {
  company.answers['page.roles'] = undefined
  await company.open('/#roles/painter')
  await expect(page.locator('#roles')).toContainText('The roles have no answer now.')
  company.answers['page.roles'] = { roles: [], unread: 2 }
  company.move('store')
  await expect(page.locator('#roles')).toContainText('2 roles could not be read.')
})
