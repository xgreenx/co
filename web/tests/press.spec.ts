import type { Page } from '@playwright/test'
import type { Ready, Stand } from '../answers.js'
import { type Company, expect, test } from './open.js'

const AT = '2026-05-04T11:00:00Z'
const RUN = 'https://github.com/acme/site/actions/runs/7'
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
const question = (page: Page) => page.getByRole('dialog', { name: 'Second question' })

test('a press sends the mark of what stands there in full, and says what became of it', async ({ company, page }, info) => {
  company.press = () => pressed
  await company.open('/#waits/2')
  for (const { name, text } of ready(company).shown.facts) await expect(open(page).locator('dl')).toContainText(name + text)
  await page.screenshot({ path: info.outputPath('press.png'), fullPage: true })
  await button(page).dblclick()
  await expect(open(page)).toContainText('It runs.')
  await expect(button(page)).toHaveCount(0)
  expect(company.sent).toEqual([{ send: 'press', item: 2, mark: '5f1c', again: false }])
  stand(company, { is: 'done', at: AT, link: 'https://github.com/acme/site/pull/12' })
  await expect(open(page).getByRole('heading', { name: /^Done, / })).toBeVisible()
})

for (const height of [500, 1400]) {
  test(`a double press opens the second question and never answers it, ${height} pixels high`, async ({ company, page }, info) => {
    await page.setViewportSize({ width: 800, height })
    ready(company).shown.again = 'This puts a new version before every customer. Merge it?'
    company.press = () => pressed
    await company.open('/#waits/2')
    await button(page).scrollIntoViewIfNeeded()
    const place = (await button(page).boundingBox())!
    await button(page).dblclick()
    await expect(question(page)).toContainText('before every customer')
    const over = (await question(page).boundingBox())!
    expect(over.y + over.height <= place.y || over.y >= place.y + place.height).toBe(true)
    await page.screenshot({ path: info.outputPath('again.png') })
    await question(page).getByRole('button', { name: 'No' }).click()
    await expect(question(page)).toBeHidden()
    expect(company.sent).toEqual([])
    await button(page).click()
    await question(page).getByRole('button', { name: 'Yes: Merge' }).click()
    await expect(open(page)).toContainText('It runs.')
    expect(company.sent).toEqual([{ send: 'press', item: 2, mark: '5f1c', again: true }])
  })
}

/** Another commit under the same merge. */
function changed(company: Company) {
  const now = structuredClone(ready(company))
  now.mark = 'a902'
  now.shown.facts[1].text = '9c0d5e1b7f3a42688d10e6b4c7a95f2e3b8d1046'
  return { is: 'ready' as const, ...now }
}

test('what changed while it was open is read before it can be pressed', async ({ company, page }) => {
  company.press = () => pressed
  await company.open('/#waits/2')
  await expect(button(page)).toHaveText('Merge')
  stand(company, changed(company))
  await expect(open(page)).toContainText('This changed while it was open: Commit.')
  await expect(open(page).locator('dt.changed')).toHaveText(['Commit'])
  await button(page).dblclick()
  await expect(button(page)).toHaveText('Merge')
  expect(company.sent).toEqual([])
  await button(page).click()
  await expect(open(page)).toContainText('It runs.')
  expect(company.sent).toEqual([{ send: 'press', item: 2, mark: 'a902', again: false }])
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
  expect(company.sent).toEqual([{ send: 'press', item: 2, mark: '5f1c', again: false }])
})

test('a key held down reads what changed and presses nothing', async ({ company, page }) => {
  company.press = () => pressed
  await company.open('/#waits/2')
  await expect(button(page)).toHaveText('Merge')
  stand(company, changed(company))
  await expect(button(page)).toHaveText('I have read what changed')
  await button(page).focus()
  for (let press = 0; press < 4; press++) await page.keyboard.down('Enter')
  await expect(button(page)).toHaveText('Merge')
  expect(company.sent).toEqual([])
  await page.keyboard.up('Enter')
  await page.keyboard.press('Enter')
  await expect(open(page)).toContainText('It runs.')
  expect(company.sent).toEqual([{ send: 'press', item: 2, mark: 'a902', again: false }])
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
  await expect(button(page)).toHaveText('I have read what changed')
  await expect(link).toBeFocused()
  await page.keyboard.press('Space')
  await page.keyboard.press('Space')
  await expect(button(page)).toHaveText('I have read what changed')
  expect(company.sent).toEqual([])
})

test('the second question goes when what it asks about has changed', async ({ company, page }) => {
  ready(company).shown.again = 'Merge it?'
  await company.open('/#waits/2')
  await button(page).click()
  await expect(question(page)).toBeVisible()
  stand(company, changed(company))
  await expect(question(page)).toBeHidden()
  await expect(button(page)).toHaveText('I have read what changed')
  expect(company.sent).toEqual([])
})

test('a press without an answer asks the list, and only what did not start is offered again', async ({ company, page }) => {
  await company.open('/#waits/2')
  await expect(button(page)).toHaveText('Merge')
  company.reads()
  await button(page).click()
  await expect(open(page)).toContainText('The press had no answer. By the list it did not start.')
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
    [{ is: 'unread' }, 'Its button comes once GitHub says how it stands'],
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

test('the card at a task leads to the button on the list', async ({ company, page }) => {
  await company.open('/#task/T-0001')
  const card = page.getByRole('dialog', { name: 'Garden shop' })
  await expect(card.locator('.press')).toHaveCount(0)
  await card.getByRole('link', { name: 'Its button is on the list' }).click()
  await expect(card).toBeHidden()
  await expect(button(page)).toBeVisible()
})
