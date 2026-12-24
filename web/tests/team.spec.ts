import type { Company } from './open.js'
import { expect, test } from './open.js'
import { SIGILS } from '../sigils.js'

const NOW = '2026-05-04T12:00:00Z'

test.beforeEach(({ page }) => page.clock.install({ time: NOW }))

/** Three on one task: one at work for 22 minutes, one that waits for it, one at rest. */
function three(company: Company) {
  const { answers } = company
  const [task, ...others] = answers['page.tasks']!.tasks
  for (const other of others) other.rows = []
  answers['page.deploys']!.deploys = []
  answers['page.members']!.members = [
    { name: 'dev-1', role: 'developer', state: 'working', since: '2026-05-04T11:30:00Z' },
    { name: 'dev-2', role: 'developer', state: 'idle', since: '2026-05-04T11:30:00Z' },
    { name: 'rev-1', role: 'reviewer', state: 'idle', since: '2026-05-04T11:30:00Z' },
  ]
  const owned = [['Calendar', 'dev-1'], ['Basket', 'dev-1'], ['Mail', 'dev-2'], ['Look', 'rev-1']] as const
  task.rows = owned.map(([id, name]) => ({ id, label: `${id}: a piece`, owners: [name], says: null, taken: null, written: null, free_for: null, on_hold: null }))
  const taken = { Calendar: '2026-05-04T09:00:00Z', Basket: '2026-05-04T11:38:00Z', Mail: null, Look: null }
  answers['page.rows']!.rows = owned.map(([id, name]) => ({ id, label: null, text: null, owners: [name], taken: taken[id], state: 'waiting', after: [], elsewhere: [], words: [] }))
  answers['msg.traffic']!.asks = [{ id: 'M-0001', since: '2026-05-04T11:49:00Z', from: 'dev-2', to: 'dev-1', read: null, review: false, state: 'waiting', task: task.id }]
}

// Breaks: take the row that comes first for the one in hand; or leave who waits in the order of the plan.
test('the team is an emblem and a number for each kind, and its page says who has what and since when', async ({ company, page }, info) => {
  three(company)
  await company.open('/#task/T-0001')
  const tile = page.locator('#card .team')
  await expect(tile.getByRole('img', { name: '2 developers, 1 reviewer' })).toHaveText('21')
  await expect(tile.locator('.sigil')).toHaveCount(2)
  await page.screenshot({ path: info.outputPath('tile.png') })
  await tile.getByRole('button', { name: 'Open Team' }).click({ position: { x: 20, y: 12 } })
  const all = page.locator('#card .mates li')
  await expect(all).toHaveCount(3)
  await expect(all.nth(0)).toContainText('developer, dev-1Basket: a piece')
  await expect(all.nth(0)).toContainText('22 min')
  await page.clock.fastForward('02:00')
  await expect(all.nth(0)).toContainText('24 min')
  await expect(all.nth(1)).toHaveClass(/under/)
  await expect(all.nth(1)).toContainText('Waits for dev-1')
  await expect(all.nth(1)).toContainText('has Mail: a piece')
  await expect(all.nth(1)).toContainText('13 min')
  await expect(all.nth(2)).toContainText('reviewer, rev-1At rest')
  await page.locator('#card .page').evaluate((one) => Promise.all(one.getAnimations().map((each) => each.finished)))
  await page.screenshot({ path: info.outputPath('team.png') })
})

// Breaks: draw a part before the names are due, keep the keys where the names come later, look an emblem up by a role's
// name, or send that name back.
test('a role reads as the company calls it, and what is sent keeps its key', async ({ company, page }) => {
  three(company)
  const { answers } = company
  answers['page.members']!.members[1] = { name: 'manager', role: 'manager', state: 'idle', since: '2026-05-04T11:30:00Z' }
  for (const row of [...answers['page.tasks']!.tasks[0]!.rows, ...answers['page.rows']!.rows]) row.owners = row.owners.map((name) => (name === 'dev-2' ? 'manager' : name))
  answers['msg.traffic']!.asks[0]!.from = 'manager'
  Object.assign(answers['page.look']!, { names: { developer: 'cook', manager: 'chef' }, sigils: { developer: 'code', manager: 'crown' } })
  const look = Promise.withResolvers<void>()
  company.held['page.look'] = look.promise
  const roles = page.waitForResponse(/page\.roles/)
  await page.clock.install()
  await company.open('/#roles/developer')
  await roles
  // After one more answer the page has drawn what it draws of the first.
  await page.evaluate(() => fetch('/answers/page.roles').then((answer) => answer.text()))
  const title = page.locator('#roles article h2').first()
  await expect(title).toHaveCount(0, { timeout: 1 })
  await page.clock.runFor(2_000)
  await expect(title).toHaveText('Developer')
  look.resolve()
  await expect(title).toHaveText('cook')
  await expect(page.getByRole('navigation', { name: 'Roles' }).getByRole('link').filter({ hasText: 'cook' })).toHaveCount(1)
  await page.getByRole('button', { name: 'One more' }).click()
  const form = page.locator('dialog.say')
  await expect(form.getByRole('heading')).toHaveText('cook')
  await expect(form).toContainText('The chef does it.')
  await form.getByRole('button', { name: 'Close' }).click()

  await company.open('/#task/T-0001')
  const tile = page.locator('#card .team')
  await expect(tile.getByRole('img', { name: '1 chef, 1 cook, 1 reviewer' })).toBeVisible()
  await expect(tile.locator('.sigil')).toHaveCount(2)
  await tile.getByRole('button', { name: 'Open Team' }).click({ position: { x: 20, y: 12 } })
  const all = page.locator('#card .mates li')
  await expect(all.nth(0)).toContainText('cook, dev-1')
  await expect(all.nth(1)).toContainText('chef, chefWaits for dev-1')

  await company.open('/#ring')
  const ring = page.getByRole('region', { name: 'Interactions' })
  await ring.getByRole('button', { name: 'chef' }).click()
  await expect(ring.locator('.told')).toContainText('chef chef')

  await company.open('/#task/T-0001')
  await page.locator('#card').getByRole('button', { name: 'Open Status' }).click()
  await page.locator('#card').getByRole('button', { name: 'Write to a member' }).click()
  await expect(form).toContainText('The chef gets a copy.')
  await form.getByRole('combobox').selectOption({ label: 'chef' })
  await form.getByLabel('Your line').fill('Bring the menu')
  await form.getByRole('button', { name: 'Send' }).click()
  await expect.poll(() => company.sent.map((sent) => (sent.send === 'ask' ? sent.word : null))).toContainEqual({ says: 'line', to: 'manager', text: 'Bring the menu' })
})

// Break: read the plan when the card opens alone.
test('a row that is taken while the card is open counts from then', async ({ company, page }) => {
  three(company)
  await company.open('/#task/T-0001')
  await page.locator('#card .team').getByRole('button', { name: 'Open Team' }).click({ position: { x: 20, y: 12 } })
  const first = page.locator('#card .mates li').first()
  await expect(first).toContainText('22 min')
  company.answers['page.rows']!.rows[0]!.taken = '2026-05-04T11:57:00Z'
  company.move('store')
  await expect(first).toContainText('Calendar: a piece')
  await expect(first).toContainText('3 min')
})

// Break: keep the times of the task that was shown before.
test('a piece has no time of another task whose piece has its name', async ({ company, page }) => {
  three(company)
  const [task, other] = company.answers['page.tasks']!.tasks
  task.rows = task.rows.filter(({ id }) => id !== 'Mail')
  other!.rows = [{ id: 'Basket', label: 'Stops: a piece', owners: ['dev-2'], says: null, taken: null, written: null, free_for: null, on_hold: null }]
  company.answers['page.members']!.members[1]!.state = 'working'
  await company.open('/#task/T-0001')
  const open = page.locator('#card .team').getByRole('button', { name: 'Open Team' })
  await open.click({ position: { x: 20, y: 12 } })
  const first = page.locator('#card .mates li').first()
  await expect(first).toContainText('22 min')
  company.answers['page.rows'] = undefined
  await page.evaluate(() => { location.hash = '#task/T-0002' })
  await open.click({ position: { x: 20, y: 12 } })
  await expect(first).toContainText('Stops: a piece')
  await expect(first).not.toContainText('min')
})

// Breaks: name the piece all the same; or say days in hours.
test('one with pieces of two tasks is at work on nobody knows which, and a long time is said in days', async ({ company, page }) => {
  three(company)
  const { answers } = company
  const [, other] = answers['page.tasks']!.tasks
  other!.rows = [{ id: 'Stops', label: null, owners: ['dev-1'], says: null, taken: null, written: null, free_for: null, on_hold: null }]
  answers['msg.traffic']!.asks = []
  answers['page.members']!.members[1]!.state = 'working'
  answers['page.rows']!.rows[2]!.taken = '2026-04-27T05:00:00Z'
  await company.open('/#task/T-0001')
  await page.locator('#card .team').getByRole('button', { name: 'Open Team' }).click({ position: { x: 20, y: 12 } })
  const all = page.locator('#card .mates li')
  await expect(all.nth(0)).toContainText(/Mail: a piece.*7 days$/)
  await expect(all.nth(1)).toHaveText('developer, dev-1At workhas Basket: a piece')
})

test('a kind without an emblem has its name, and so have those that nobody knows', async ({ company, page }) => {
  three(company)
  company.answers['page.look']!.sigils = {}
  company.answers['page.members']!.members.pop()
  await company.open('/#task/T-0001')
  const tile = page.locator('#card .team')
  await expect(tile.getByRole('img', { name: '2 developers, 1 not known here' })).toHaveText('developer2not known1')
  await expect(tile.locator('.sigil')).toHaveCount(0)
})

// Break: let the names have the signs' height again, or no whole number of lines.
for (const [width, height] of [[393, 659], [375, 560], [1280, 800]] as const) {
  test(`names without signs are never cut in half at ${width} by ${height}`, async ({ company, page }, info) => {
    company.answers['page.look']!.sigils = {}
    await page.setViewportSize({ width, height })
    await company.open('#task/T-0001')
    const kinds = page.locator('#card .team .kinds')
    await expect(kinds.locator('small').first()).toBeVisible()
    await page.screenshot({ path: info.outputPath('names.png') })
    const cut = await kinds.evaluate((all) => {
      const body = all.closest('.body')!.getBoundingClientRect().bottom
      const end = Math.min(all.getBoundingClientRect().bottom, body)
      return [...all.children].map((one) => one.getBoundingClientRect()).filter(({ top, bottom }) => top < end - 1 && bottom > end + 1).length
    })
    expect(cut).toBe(0)
  })
}

// Break: leave each emblem as large as beside few.
test('eleven kinds stand whole on the smallest phone', async ({ company, page }, info) => {
  await page.setViewportSize({ width: 360, height: 560 })
  const { answers } = company
  const roles = Object.keys(SIGILS)
  answers['page.look']!.sigils = Object.fromEntries(roles.map((name) => [name, name]))
  answers['page.members']!.members = roles.flatMap((role, i) => Array.from({ length: i ? 1 : 12 }, (_, n) => ({ name: `${role}-${n}`, role, state: 'idle' as const, since: NOW })))
  answers['page.tasks']!.tasks[0].rows = answers['page.members']!.members.map(({ name }) => ({ id: name, label: null, owners: [name], says: null, taken: null, written: null, free_for: null, on_hold: null }))
  await company.open('/#task/T-0001')
  const tile = page.locator('#card .team')
  await expect(tile.locator('.sigil')).toHaveCount(11)
  await page.screenshot({ path: info.outputPath('eleven.png') })
  for (const one of await tile.locator('.kinds > span').all()) await expect(one).toBeInViewport({ ratio: 0.95 })
})

// Break: give the last row of the wide card one height, whatever it holds.
for (const width of [1280, 700]) {
  test(`eight kinds and what is done stand whole at ${width} by 800`, async ({ company, page }, info) => {
    await page.setViewportSize({ width, height: 800 })
    const { answers } = company
    const roles = Object.keys(SIGILS).slice(0, 8)
    answers['page.look']!.sigils = Object.fromEntries(roles.map((name) => [name, name]))
    answers['page.members']!.members = roles.flatMap((role, i) => Array.from({ length: i ? 2 : 12 }, (_, n) => ({ name: `${role}-${n}`, role, state: 'idle' as const, since: NOW })))
    answers['page.tasks']!.tasks[0].rows = answers['page.members']!.members.map(({ name }) => ({ id: name, label: null, owners: [name], says: null, taken: null, written: null, free_for: null, on_hold: null }))
    await company.open('/#task/T-0001')
    await expect(page.locator('#card .team .sigil')).toHaveCount(8)
    await page.screenshot({ path: info.outputPath('eight.png') })
    for (const one of await page.locator('#card .team .kinds > span, #card .parts .body > *').all()) await expect(one).toBeInViewport({ ratio: 0.95 })
  })
}
