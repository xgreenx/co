import type { Page } from '@playwright/test'
import type { Ready, Stand } from '../answers.js'
import { sample } from './answers.js'
import { type Company, expect, test } from './open.js'

const AT = '2026-05-04T11:00:00Z'
const RUN = 'https://github.com/acme/site/actions/runs/7'
/** The mark of the merge on the list. */
const MARK = (sample()['page.waits']!.items[1]!.stand as Ready).mark
const pressed: Stand = { is: 'pressed', at: AT, link: null }

/** The merge on the list, as it can be pressed. */
const merge = (company: Company) => company.answers['page.waits']!.items[1]
const ready = (company: Company) => merge(company).stand as Ready
const stand = (company: Company, now: Stand) => {
  merge(company).stand = now
  company.move('waits')
}
const open = (page: Page) => page.locator('#waits details[open]')
const button = (page: Page) => open(page).locator('.press')

test('a press sends the mark of what stands there in full, and says what became of it', async ({ company, page }, info) => {
  company.press = () => pressed
  await company.open('/#waits/2')
  for (const { name, text } of ready(company).shown.facts) await expect(open(page).locator('dl')).toContainText(name + text)
  await page.screenshot({ path: info.outputPath('press.png'), fullPage: true })
  await button(page).dblclick()
  await expect(open(page)).toContainText('It runs.')
  await expect(button(page)).toHaveCount(0)
  expect(company.sent).toEqual([{ send: 'press', item: 2, mark: MARK }])
  stand(company, { is: 'done', at: AT, link: 'https://github.com/acme/site/pull/12' })
  await expect(open(page).getByRole('heading', { name: /^Done, / })).toBeVisible()
})

/** Another commit under the same merge. */
function changed(company: Company) {
  const now = structuredClone(ready(company))
  now.mark = 'a902'
  now.shown.facts[1].text = '9c0d5e1b7f3a42688d10e6b4c7a95f2e3b8d1046'
  return { is: 'ready' as const, ...now }
}

test('what changed while it was open is marked and takes no press for a moment; a later one carries what stands there', async ({ company, page }) => {
  await page.clock.install({ time: new Date(AT) })
  company.press = () => pressed
  await company.open('/#waits/2')
  await expect(button(page)).toHaveText('Merge')
  await page.clock.pauseAt(new Date('2026-05-04T11:01:00Z'))
  stand(company, changed(company))
  await expect(open(page)).toContainText('This changed while it was open: Commit.')
  await expect(open(page).locator('dt.changed')).toHaveText(['Commit'])
  await expect(button(page)).toHaveText('Merge')
  await button(page).click()
  await expect(open(page)).not.toContainText('Sent.')
  expect(company.sent).toEqual([])
  await page.clock.runFor(500)
  await button(page).click()
  await expect(open(page)).toContainText('It runs.')
  expect(company.sent).toEqual([{ send: 'press', item: 2, mark: 'a902' }])
})

/** Break: leave the mark off the button. */
test('a press sends the newest mark, though all that he reads stays the same', async ({ company, page }) => {
  await page.clock.install({ time: new Date(AT) })
  company.press = () => pressed
  await company.open('/#waits/2')
  await expect(button(page)).toHaveText('Merge')
  await page.clock.pauseAt(new Date('2026-05-04T11:01:00Z'))
  const told = page.waitForResponse((response) => response.url().includes('/answers/page.waits'))
  stand(company, { is: 'ready', ...structuredClone(ready(company)), mark: 'a902' })
  await (await told).finished()
  await expect(button(page)).toHaveAttribute('data-mark', 'a902')
  await page.clock.runFor(500)
  await button(page).click()
  await expect(open(page)).toContainText('It runs.')
  expect(company.sent).toEqual([{ send: 'press', item: 2, mark: 'a902' }])
})

test('what GitHub tells first is no change, and what differs from it later is one', async ({ company, page }) => {
  const whole = ready(company)
  const bare = structuredClone(whole)
  bare.shown.facts = whole.shown.facts.filter(({ name }) => name !== 'Title')
  bare.shown.notes = ['GitHub has not said yet how it stands.']
  /** @param unread whether GitHub has yet to tell of it */
  const tells = (now: Ready, unread: boolean) => {
    Object.assign(merge(company), { unread })
    stand(company, { is: 'ready', ...now })
  }
  tells(bare, true)
  await company.open('/#waits/2')
  await expect(open(page)).toContainText('GitHub has not said yet')
  tells(whole, false)
  await expect(open(page).locator('dl')).toContainText('Title')
  await expect(open(page)).not.toContainText('This changed while it was open')
  // It forgets what GitHub told after a while.
  tells(bare, true)
  await expect(open(page)).toContainText('GitHub has not said yet')
  await expect(open(page)).not.toContainText('This changed while it was open')
  tells({ ...whole, shown: { ...whole.shown, notes: ['A check is red.'] } }, false)
  await expect(open(page)).toContainText('This changed while it was open: a note.')
})

test('a commit that changed before GitHub told of it is marked', async ({ company, page }) => {
  merge(company).unread = true
  await company.open('/#waits/2')
  await expect(button(page)).toHaveText('Merge')
  merge(company).unread = false
  stand(company, changed(company))
  await expect(open(page)).toContainText('This changed while it was open: Commit.')
})

test('a press on its way is the only one, though its item changes meanwhile', async ({ company, page }) => {
  const answer = Promise.withResolvers<Stand>()
  company.press = () => answer.promise
  await company.open('/#waits/2')
  await button(page).click()
  await expect(open(page)).toContainText('Sent. Waiting for the answer…')
  stand(company, changed(company))
  await expect(open(page)).toContainText('This changed while it was open: Commit.')
  await expect(open(page)).toContainText('Sent. Waiting for the answer…')
  await expect(button(page)).toHaveCount(0)
  answer.resolve(pressed)
  await expect(open(page)).toContainText('It runs.')
  await expect(button(page)).toHaveCount(0)
  expect(company.sent).toEqual([{ send: 'press', item: 2, mark: MARK }])
})

test('a key held down presses once', async ({ company, page }) => {
  company.press = () => ({ is: 'failed', at: AT, why: 'The branch moved.', link: RUN, next: { ...ready(company) } })
  await company.open('/#waits/2')
  await button(page).focus()
  for (let press = 0; press < 4; press++) await page.keyboard.down('Enter')
  await expect(open(page)).toContainText('The branch moved.')
  await button(page).focus()
  for (let press = 0; press < 4; press++) await page.keyboard.down('Enter')
  expect(company.sent).toHaveLength(1)
})
test('the space bar at a link of an item never presses its button, whatever is drawn again', async ({ company, page }) => {
  await company.open('/#waits/2')
  const link = open(page).getByRole('link', { name: 'Open it on GitHub' })
  await expect(button(page)).toHaveText('Merge')
  await link.focus()
  merge(company).details!.because = 'Both reviewers have approved it.'
  company.move('waits')
  await expect(open(page)).toContainText('Both reviewers have approved it.')
  await expect(link).toBeFocused()
  await page.keyboard.press('Space')
  stand(company, changed(company))
  await expect(open(page)).toContainText('This changed while it was open: Commit.')
  await expect(link).toBeFocused()
  await page.keyboard.press('Space')
  await page.keyboard.press('Space')
  await expect(button(page)).toHaveText('Merge')
  expect(company.sent).toEqual([])
})

test('a refused press says why, and what stands there now can be pressed', async ({ company, page }) => {
  company.press = () => {
    stand(company, changed(company))
    return { refused: 'item 2 has changed since it was read' }
  }
  await company.open('/#waits/2')
  await button(page).click()
  await expect(open(page)).toContainText('Nothing was pressed: “Merge the calendar” has changed since it was read.')
  await expect(open(page)).toContainText('This changed while it was open: Commit.')
  await expect(button(page)).toBeEnabled()
  expect(company.sent).toHaveLength(1)
})

test('a note that comes while it is open is marked, and a press goes at once', async ({ company, page }) => {
  await page.clock.install({ time: new Date(AT) })
  company.press = () => pressed
  await company.open('/#waits/2')
  await expect(button(page)).toBeVisible()
  await page.clock.pauseAt(new Date('2026-05-04T11:01:00Z'))
  const now = structuredClone(ready(company))
  now.shown.notes.push('A check is red: tests.')
  stand(company, { is: 'ready', ...now })
  await expect(open(page)).toContainText('This changed while it was open: a note.')
  await button(page).click()
  await expect(open(page)).toContainText('It runs.')
  expect(company.sent).toEqual([{ send: 'press', item: 2, mark: MARK }])
})

test('a press without an answer asks the list, and only what did not start is offered again', async ({ company, page }) => {
  await company.open('/#waits/2')
  await expect(button(page)).toHaveText('Merge')
  company.reads()
  await button(page).click()
  await expect(open(page)).toContainText('The press had no answer. The list does not show it yet. It may still start.')
  expect(company.reads()).toEqual(['page.waits'])
  company.press = () => {
    merge(company).stand = pressed
    return undefined
  }
  await button(page).click()
  await expect(open(page)).toContainText('It runs.')
  await expect(button(page)).toHaveCount(0)
})

test('a list from before a press says nothing about it, however late it comes', async ({ company, page }) => {
  await company.open('/#waits/2')
  await expect(button(page)).toHaveText('Merge')
  const before = Promise.withResolvers<void>()
  company.held['page.waits'] = before.promise
  company.reads()
  company.move('waits')
  await expect.poll(() => company.reads()).toContain('page.waits')
  delete company.held['page.waits']
  company.press = () => {
    merge(company).stand = pressed
    return undefined
  }
  await button(page).click()
  await expect(open(page)).toContainText('It runs.')
  company.reads()
  before.resolve()
  await expect.poll(() => company.reads()).toContain('page.waits')
  await expect(open(page)).toContainText('It runs.')
  await expect(button(page)).toHaveCount(0)
})

test('what the list says of a press by its answer stands over that answer', async ({ company, page }) => {
  const answer = Promise.withResolvers<Stand>()
  company.press = () => answer.promise
  await company.open('/#waits/2')
  await button(page).click()
  await expect(open(page)).toContainText('Sent. Waiting for the answer…')
  stand(company, { is: 'failed', at: AT, why: 'The branch moved.', link: RUN, next: null })
  await expect(open(page)).toContainText('The branch moved.')
  const answered = page.waitForResponse('**/press')
  answer.resolve(pressed)
  await (await answered).finished()
  await page.evaluate(() => new Promise(requestAnimationFrame))
  await expect(open(page)).toContainText('The branch moved.')
  await expect(open(page)).not.toContainText('It runs.')
})

test('while the list has no answer either, nothing can be pressed again', async ({ company, page }) => {
  await company.open('/#waits/2')
  await expect(button(page)).toHaveText('Merge')
  const list = Promise.withResolvers<void>()
  company.held['page.waits'] = list.promise
  await button(page).click()
  await expect(page.locator('#waits')).toContainText('What waits on you has no answer now.', { timeout: 15_000 })
  await expect(button(page)).toHaveCount(0)
  expect(company.sent).toHaveLength(1)
  merge(company).stand = pressed
  list.resolve()
  company.move('waits')
  await expect(page.locator('#waits')).toContainText('It runs.')
  await expect(button(page)).toHaveCount(0)
})

test('each stand says itself, and a failed one can be pressed again', async ({ company, page }) => {
  const again = { shown: ready(company).shown, mark: ready(company).mark }
  await company.open('/#waits/2')
  const stands: [Stand, string][] = [
    [{ is: 'stopped', why: ['A check is red.'] }, 'A check is red.'],
    [{ is: 'listed', list: 4 }, 'It waits for its turn.'],
    [{ is: 'unanswered', at: AT, link: RUN }, 'nothing says what became of it'],
    [{ is: 'failed', at: AT, why: 'The branch moved.', link: RUN, next: null }, 'The branch moved.'],
  ]
  for (const [now, words] of stands) {
    stand(company, now)
    await expect(open(page)).toContainText(words)
    await expect(button(page)).toHaveCount(0)
  }
  stand(company, { is: 'failed', at: AT, why: 'The branch moved.', link: RUN, next: again })
  await expect(button(page)).toHaveText('Merge')
  company.press = () => pressed
  await button(page).click()
  await expect(open(page)).toContainText('It runs.')
})

test('a held merge has its button, grey, with who holds it and why, until the hold is lifted', async ({ company, page }, info) => {
  const free = ready(company)
  const by = [{ by: 'lead-1', since: AT, reason: ['The index is missing.', 'It comes today.'] }]
  stand(company, { is: 'held', by, why: [] })
  await company.open('/#waits/2')
  const grey = open(page).getByRole('button', { name: 'On hold' })
  await expect(grey).toBeDisabled()
  await expect(button(page)).toHaveCount(0)
  await expect(open(page)).toContainText(/lead-1 holds it since .*The index is missing\.It comes today\./)
  await expect(open(page)).not.toContainText('This stops it too')
  await page.screenshot({ path: info.outputPath('held.png') })
  const part = 'https://github.com/acme/shop/pull/8'
  stand(company, { is: 'held', by: [{ ...by[0], part }], why: [] })
  await expect(open(page)).toContainText(/lead-1 holds acme\/shop\/pull\/8, which it joins, since /)
  await expect(open(page).locator(`a[href="${part}"]`)).toBeVisible()
  stand(company, { is: 'held', by, why: ['A check is red.'] })
  await expect(open(page)).toContainText('This stops it tooA check is red.')
  stand(company, { is: 'held', by, why: [], failed: { at: AT, why: 'The branch moved.', link: RUN } })
  await expect(open(page)).toContainText(/Its last press failed, .*The branch moved\./)
  await expect(open(page).locator(`a[href="${RUN}"]`)).toBeVisible()
  await expect(open(page)).not.toContainText('This stops it too')
  stand(company, { is: 'ready', ...free })
  await expect(button(page)).toBeEnabled()
  await expect(grey).toHaveCount(0)
})

test('a merge with a conflict has its button, grey, with who fixes it, until the conflict is gone', async ({ company, page }, info) => {
  const free = ready(company)
  stand(company, { is: 'conflict', by: 'dev-2', why: [] })
  await company.open('/#waits/2')
  const grey = open(page).getByRole('button', { name: 'Conflict, dev-2 is fixing it' })
  await expect(grey).toBeDisabled()
  await expect(button(page)).toHaveCount(0)
  await page.screenshot({ path: info.outputPath('conflict.png') })
  stand(company, { is: 'conflict', by: 'dev-2', why: ['A check is red.'], failed: { at: AT, why: 'The branch moved.', link: RUN } })
  await expect(open(page)).toContainText('A check is red.')
  await expect(open(page)).toContainText(/Its last press failed, .*The branch moved\./)
  stand(company, { is: 'ready', ...free })
  await expect(button(page)).toBeEnabled()
  await expect(grey).toHaveCount(0)
})

test('a held merge stands on the card with its grey button and why, and a line without room is left out whole', async ({ company, page }, info) => {
  await page.setViewportSize({ width: 360, height: 560 })
  const { first } = two(company)
  first.stand = { is: 'held', by: [{ by: 'lead-1', since: AT, reason: ['The index is missing, so the first read of each shop would take minutes.', 'It comes today.'] }], why: [] }
  await company.open('/#task/T-0001')
  const card = page.locator('#card')
  await expect(card.locator('.needs').getByRole('button', { name: 'On hold' })).toBeDisabled()
  await expect(card.locator('.needs')).toContainText('It comes today.')
  await expect(card.locator('.needs').getByRole('link', { name: 'acme/site#12' })).toBeInViewport({ ratio: 1 })
  await page.screenshot({ path: info.outputPath('held.png') })
  const cut = await card.locator('.status .some').evaluate((list) => [...list.children].some((line) => {
    const [all, one] = [list.getBoundingClientRect(), line.getBoundingClientRect()]
    return one.left < all.right && one.bottom > all.bottom + 1
  }))
  expect(cut).toBe(false)
})

test('a button on the page of what waits acts at once and tells there what became of it', async ({ company, page }, info) => {
  company.press = () => pressed
  await company.open('/#task/T-0001')
  const card = page.getByRole('dialog', { name: 'Garden shop' })
  await card.getByRole('button', { name: 'Open Needs you' }).click({ position: { x: 20, y: 12 } })
  const ask = card.locator('.ask', { hasText: 'Merge the calendar' })
  const all = ask.locator('details')
  await expect(ask.locator('.press')).toBeVisible()
  await expect(all.locator('dl')).toBeHidden()
  await all.locator('summary').click()
  for (const { name, text } of ready(company).shown.facts) await expect(all.locator('dl')).toContainText(name + text)
  await page.screenshot({ path: info.outputPath('ask.png') })
  await ask.locator('.press').dblclick()
  await expect(ask).toContainText('It runs.')
  await expect(ask.locator('.press')).toHaveCount(0)
  await expect(all).toHaveAttribute('open')
  expect(company.sent).toEqual([{ send: 'press', item: 2, mark: MARK }])
  stand(company, { is: 'done', at: AT, link: 'https://github.com/acme/site/pull/12' })
  await expect(ask.getByRole('heading', { name: /^Done, / })).toBeVisible()
})

test('what changed while a card was open is marked on it, whatever the list showed', async ({ company, page }) => {
  await company.open('/#waits/2')
  await expect(button(page)).toHaveText('Merge')
  await page.evaluate(() => { location.hash = 'task/T-0001' })
  await page.getByRole('button', { name: 'Open Needs you' }).click({ position: { x: 20, y: 12 } })
  const ask = page.getByRole('dialog').locator('.ask', { hasText: 'Merge the calendar' })
  await expect(ask.locator('.press')).toBeVisible()
  await expect(ask).not.toContainText('This changed while it was open')
  stand(company, changed(company))
  await expect(ask).toContainText('This changed while it was open: Commit.')
  await expect(ask.locator('.press')).toHaveText('Merge')
})

/** The merge stands first on the card, a second one after it. */
function two(company: Company) {
  const waits = company.answers['page.waits']!
  const first = merge(company)
  const second = { ...structuredClone(first), n: 7, what: 'Merge the bill', link: 'https://github.com/acme/site/pull/14' }
  if (second.stand?.is === 'ready') second.stand.mark = 'c3d4'
  waits.items = [first, second]
  return { first, second }
}

test('the red tile merges at once beside its link, then the next one takes its place', async ({ company, page }, info) => {
  await page.clock.install({ time: '2026-05-04T12:00:00Z' })
  two(company)
  company.press = () => pressed
  await company.open('/#task/T-0001')
  const tile = page.locator('#card .needs')
  await expect(tile).toContainText('Merge the calendar')
  await page.clock.pauseAt('2026-05-04T12:01:00Z')
  await expect(tile).toContainText('1 more')
  await expect(tile.getByRole('link', { name: 'acme/site#12' })).toHaveAttribute('href', 'https://github.com/acme/site/pull/12')
  await tile.locator('.press').click()
  await expect(tile).toContainText('It runs.')
  await expect(tile).toContainText('You pressed')
  await expect(page.getByRole('button', { name: 'Chat, 1 question waits on you' })).toBeVisible()
  await page.screenshot({ path: info.outputPath('pressed.png') })
  await page.clock.runFor(1_600)
  await expect(tile).toContainText('Merge the bill')
  await expect(tile).not.toContainText('more')
  // A press meant for the one before it falls on nothing.
  await expect(tile.locator('.acts')).toHaveAttribute('inert')
  await page.clock.runFor(500)
  await tile.locator('.press').click()
  await expect(tile).toContainText('It runs.')
  expect(company.sent.map((sent) => sent.send === 'press' && [sent.item, sent.mark])).toEqual([[2, MARK], [7, 'c3d4']])
})

test('one that is answered elsewhere gives its place to the next, which takes no press at first', async ({ company, page }) => {
  await page.clock.install({ time: '2026-05-04T12:00:00Z' })
  const { second } = two(company)
  await company.open('/#task/T-0001')
  const tile = page.locator('#card .needs')
  await expect(tile).toContainText('Merge the calendar')
  await page.clock.pauseAt('2026-05-04T12:01:00Z')
  company.answers['page.waits']!.items = [second]
  company.move('waits')
  await expect(tile).toContainText('Merge the bill')
  await expect(tile.locator('.acts')).toHaveAttribute('inert')
  await page.clock.runFor(500)
  await expect(tile.locator('.acts')).not.toHaveAttribute('inert')
  company.answers['page.waits']!.items = []
  company.move('waits')
  await expect(tile).toBeHidden()
  await expect(page.getByRole('button', { name: 'Chat', exact: true })).toBeVisible()
})
