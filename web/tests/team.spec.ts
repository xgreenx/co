import type { Company } from './open.js'
import { expect, test } from './open.js'

const NOW = '2026-05-04T12:00:00Z'

test.beforeEach(({ page }) => page.clock.install({ time: NOW }))

/** Three on one task: one at work for 22 minutes, one that waits for it, one at rest. */
function three(company: Company) {
  const { answers } = company
  const [task] = answers['page.tasks']!.tasks
  answers['page.deploys']!.deploys = []
  answers['page.members']!.members = [
    { name: 'dev-1', role: 'developer', state: 'working', since: '2026-05-04T11:30:00Z' },
    { name: 'dev-2', role: 'developer', state: 'idle', since: '2026-05-04T11:30:00Z' },
    { name: 'rev-1', role: 'reviewer', state: 'idle', since: '2026-05-04T11:30:00Z' },
  ]
  const owned = [['Calendar', 'dev-1'], ['Basket', 'dev-1'], ['Mail', 'dev-2'], ['Look', 'rev-1']] as const
  task.rows = owned.map(([id, name]) => ({ id, label: `${id}: a piece`, owners: [name], free_for: null, on_hold: null }))
  const taken = { Calendar: '2026-05-04T09:00:00Z', Basket: '2026-05-04T11:38:00Z', Mail: null, Look: null }
  answers['page.rows']!.rows = owned.map(([id, name]) => ({ id, label: null, owners: [name], taken: taken[id], state: 'waiting', after: [], elsewhere: [], words: [] }))
  answers['msg.traffic']!.asks = [{ id: 'M-0001', since: '2026-05-04T11:49:00Z', from: 'dev-2', to: 'dev-1', read: null, review: false, state: 'waiting', task: task.id }]
}

// Breaks: take the row that comes first for the one in hand; or leave who waits in the order of the plan.
test('the team shows who has what in hand and since when, and who waits for whom', async ({ company, page }, info) => {
  three(company)
  await company.open('/#task/T-0001')
  const tile = page.locator('#card .team')
  await expect(tile.locator('li').first()).toHaveText('developer22 min')
  await expect(tile.locator('li')).toHaveText(['developer22 min', 'developerwaits', 'reviewerrests'])
  await expect(tile.locator('li .sigil')).toHaveCount(3)
  await page.clock.fastForward('02:00')
  await expect(tile.locator('li').first()).toHaveText('developer24 min')
  await page.screenshot({ path: info.outputPath('tile.png') })
  await tile.getByRole('button', { name: 'Open Team' }).click({ position: { x: 20, y: 12 } })
  const all = page.locator('#card .mates li')
  await expect(all).toHaveCount(3)
  await expect(all.nth(0)).toContainText('developer, dev-1Basket: a piece')
  await expect(all.nth(1)).toHaveClass(/under/)
  await expect(all.nth(1)).toContainText('Waits for dev-1')
  await expect(all.nth(1)).toContainText('has Mail: a piece')
  await expect(all.nth(1)).toContainText('13 min')
  await expect(all.nth(2)).toContainText('reviewer, rev-1At rest')
  await page.locator('#card .page').evaluate((one) => Promise.all(one.getAnimations().map((each) => each.finished)))
  await page.screenshot({ path: info.outputPath('team.png') })
})

// Break: read the plan when the card opens alone.
test('a row that is taken while the card is open counts from then', async ({ company, page }) => {
  three(company)
  await company.open('/#task/T-0001')
  const tile = page.locator('#card .team')
  await expect(tile.locator('li').first()).toHaveText('developer22 min')
  company.answers['page.rows']!.rows[0]!.taken = '2026-05-04T11:57:00Z'
  company.move('store')
  await expect(tile.locator('li').first()).toHaveText('developer3 min')
})

test('a member whose role has no emblem has its role alone, and one that nobody knows its name', async ({ company, page }) => {
  three(company)
  company.answers['page.look']!.sigils = {}
  company.answers['page.members']!.members.pop()
  await company.open('/#task/T-0001')
  const tile = page.locator('#card .team')
  await expect(tile.locator('li')).toHaveText(['developer22 min', 'developerwaits', 'rev-1rests'])
  await expect(tile.locator('.sigil')).toHaveCount(0)
})
