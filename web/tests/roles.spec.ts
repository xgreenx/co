import { expect, test } from './open.js'

test('each role is shown with its setup and its whole prompt', async ({ company, page }, info) => {
  company.answers['page.roles']!.roles[1]!.changed = null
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
  await expect(page.locator('#count')).toContainText('2 of them kept off this page; ask in the chat')
  expect(company.reads().filter((name) => name === 'page.roles')).toHaveLength(1)
})

test('a new answer elsewhere leaves the prompt that is being read', async ({ company, page }) => {
  await company.open('/#roles/developer')
  const text = page.locator('#roles .text').first()
  await expect(text).toContainText('You build the shop.')
  const node = (await text.elementHandle())!
  company.answers['page.waits']!.hidden = 2
  company.move('waits')
  await expect(page.locator('#count')).toContainText('2 of them kept off this page; ask in the chat')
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

test('another role begins at its name, however far the last one was read', async ({ company, page }) => {
  const [first, second] = company.answers['page.roles']!.roles
  const long = (whose: string) =>
    Array.from({ length: 40 }, (_, i) => ({ depth: 2, title: `${whose} ${i}`, text: 'A line of the prompt.\n'.repeat(12) }))
  first!.prompt = long('Developer')
  second!.prompt = long('Reviewer')
  await company.open('/#roles/developer')
  const role = page.locator('#roles article')
  await expect(role).toContainText('Developer 39')
  await page.evaluate(() => scrollTo(0, 5000))
  await page.locator('#roles nav a', { hasText: 'Reviewer' }).evaluate((link: HTMLElement) => link.click())
  await expect(role).toContainText('Reviewer 39')
  await expect(role.getByRole('heading', { name: 'Reviewer', exact: true })).toBeInViewport()
})

test('the keyboard stays at the role it opened', async ({ company, page }) => {
  await company.open('/#roles')
  const link = page.locator('#roles nav a', { hasText: 'Reviewer' })
  await link.focus()
  await page.keyboard.press('Enter')
  await expect(page.locator('#roles article')).toContainText('What breaks an order.')
  await expect(link).toBeFocused()
})

test('who holds a role follows the staff', async ({ company, page }) => {
  await company.open('/#roles')
  const role = page.locator('#roles article')
  await expect(role).toContainText('dev-3')
  company.answers['page.roles']!.roles[0]!.members = [{ name: 'dev-9', current: true }]
  company.move('staff')
  await expect(role).toContainText('dev-9')
  // Nothing tells of this one, but the view is opened again.
  company.answers['page.roles']!.roles[0]!.members = [{ name: 'dev-8', current: true }]
  await page.getByRole('link', { name: 'Versions' }).click()
  await page.getByRole('link', { name: 'Roles' }).click()
  await expect(role).toContainText('dev-8')
})

test('a slow answer comes though the company moves on, and is asked again where the staff changed meanwhile', async ({ company, page }) => {
  const slow = Promise.withResolvers<void>()
  company.held['page.roles'] = slow.promise
  await company.open('/#roles')
  await expect.poll(() => company.reads()).toContain('page.roles')
  company.answers['page.roles']!.roles[0]!.members = [{ name: 'dev-9', current: true }]
  company.answers['page.waits']!.hidden = 2
  company.move('staff')
  company.move('waits')
  await expect(page.locator('#count')).toContainText('2 of them kept off this page; ask in the chat')
  expect(company.reads().filter((name) => name === 'page.roles')).toHaveLength(0)
  slow.resolve()
  await expect(page.locator('#roles article')).toContainText('dev-9')
  expect(company.reads().filter((name) => name === 'page.roles')).toHaveLength(1)
})
