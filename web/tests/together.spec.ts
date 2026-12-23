import type { Page } from '@playwright/test'
import type { PressedList, Ready, Stand } from '../answers.js'
import { type Company, expect, test } from './open.js'

const AT = '2026-05-04T11:00:00Z'
const RUN = 'https://github.com/acme/site/actions/runs/7'

/** A version of the shop to start on a network. */
const start = (network: string, mark: string): Ready => ({
  mark,
  shown: {
    words: 'Start the workflow',
    facts: [
      { name: 'Network', text: network },
      { name: 'Version', text: '1.4.0' },
    ],
    notes: [],
    again: network === 'mainnet' ? 'This is what customers use. Start it?' : null,
  },
})
const READY: Record<number, Ready> = { 1: start('testnet', 'aa'), 2: start('mainnet', 'bb'), 3: start('backup', 'cc') }

/** Three items that can be pressed, and an answer to the question for some of them. */
function three(company: Company) {
  const { items } = company.answers['page.waits']!
  for (const item of items) item.stand = { is: 'ready', ...READY[item.n] }
  company.ask = (all) => ({
    mark: `list-${all.join('-')}`,
    shown: { again: `Run these ${all.length}, one after the other, in this order?`, items: all.map((item) => ({ item, shown: READY[item].shown })) },
  })
}

const pressed = (stand: PressedList['stand'], ...stands: Stand[]): PressedList => ({
  list: 4,
  at: AT,
  stand,
  items: stands.map((stand, i) => ({ item: i + 1, words: 'Start the workflow', stand })),
})
const listed: Stand = { is: 'listed', list: 4 }
const done: Stand = { is: 'done', at: AT, link: RUN }

const several = (page: Page) => page.locator('.several')
const question = (page: Page) => page.getByRole('dialog', { name: 'Second question' })
const lists = (company: Company, ...now: PressedList[]) => {
  company.answers['page.waits']!.lists = now
  company.move('waits')
}

test('all are chosen at once, read in full in one question, and sent with one press', async ({ company, page }, info) => {
  three(company)
  company.press = () => pressed({ is: 'runs' }, { is: 'pressed', at: AT, link: RUN }, listed, listed)
  await company.open('/#waits')
  await expect(several(page).getByRole('button')).toBeDisabled()
  await several(page).getByLabel('All of them').check()
  await page.screenshot({ path: info.outputPath('choice.png') })
  await several(page).getByRole('button', { name: 'Read 3 and press once' }).dblclick()
  await expect(question(page).getByRole('heading').first()).toHaveText('Run these 3, one after the other, in this order?')
  await expect(question(page).locator('ol > li')).toHaveText([
    /^Offer delivery on Sundays\?Networktestnet/,
    /^Merge the calendarNetworkmainnetVersion1\.4\.0This is what customers use\. Start it\?$/,
    /^Order new paperNetworkbackup/,
  ])
  await page.screenshot({ path: info.outputPath('question.png') })
  expect(company.sent).toEqual([])
  await question(page).getByRole('button', { name: 'Yes: run all 3' }).click()
  await expect(several(page)).toContainText('0 of 3 done, it runs')
  expect(company.sent).toEqual([{ send: 'press_list', items: [1, 2, 3], mark: 'list-1-2-3' }])
  lists(company, pressed({ is: 'runs' }, done, { is: 'pressed', at: AT, link: RUN }, listed))
  await expect(several(page)).toContainText('1 of 3 done, it runs')
  await page.screenshot({ path: info.outputPath('runs.png') })
})

test('a read that changes nothing here leaves the boxes and buttons in place', async ({ company, page }) => {
  three(company)
  await company.open('/#waits')
  await several(page).getByLabel('Order new paper').check()
  const press = await several(page).getByRole('button', { name: 'Read 1 and press once' }).elementHandle()
  company.answers['page.waits']!.hidden = 7
  company.move('waits')
  await expect(page.locator('#waits')).toContainText('7 more wait whose words are not shown here.')
  expect(await press!.evaluate((button) => button.isConnected)).toBe(true)
})

test('a read between a press and its answer leaves no word of a change', async ({ company, page }) => {
  three(company)
  const answer = Promise.withResolvers<PressedList>()
  company.press = () => {
    for (const item of company.answers['page.waits']!.items) item.stand = listed
    company.move('waits')
    return answer.promise
  }
  await company.open('/#waits')
  await several(page).getByLabel('All of them').check()
  await several(page).getByRole('button', { name: 'Read 3 and press once' }).click()
  await question(page).getByRole('button', { name: 'Yes: run all 3' }).click()
  await expect(page.locator('#waits details[open]')).toContainText('It waits for its turn.')
  await expect(several(page)).not.toContainText('no longer chosen')
  answer.resolve(pressed({ is: 'runs' }, listed, listed, listed))
  await expect(several(page)).toContainText('0 of 3 done, it runs')
  await expect(several(page)).not.toContainText('no longer chosen')
})

test('an item on its way in a list takes no press of its own, though it changes meanwhile', async ({ company, page }) => {
  three(company)
  const answer = Promise.withResolvers<PressedList>()
  company.press = () => answer.promise
  await company.open('/#waits')
  const item = page.locator('#waits details[open]')
  await expect(item.locator('.press')).toHaveText('Start the workflow')
  await several(page).getByLabel('All of them').check()
  await several(page).getByRole('button', { name: 'Read 3 and press once' }).click()
  await question(page).getByRole('button', { name: 'Yes: run all 3' }).click()
  await expect(item).toContainText('Sent. Waiting for the answer…')
  company.answers['page.waits']!.items[0].stand = { is: 'ready', ...start('devnet', 'dd') }
  company.move('waits')
  await expect(item).toContainText('Networkdevnet')
  await expect(item).toContainText('Sent. Waiting for the answer…')
  await expect(item.locator('.press')).toHaveCount(0)
  await expect(several(page).getByRole('button', { name: 'Read 3 and press once' })).toBeDisabled()
  answer.resolve(pressed({ is: 'runs' }, listed, listed, listed))
  await expect(several(page)).toContainText('0 of 3 done, it runs')
  expect(company.sent).toHaveLength(1)
})

test('what is pressed alone goes into no list until its answer is there', async ({ company, page }) => {
  three(company)
  const answer = Promise.withResolvers<Stand>()
  company.press = () => answer.promise
  await company.open('/#waits')
  await several(page).getByLabel('All of them').check()
  const read = several(page).getByRole('button', { name: 'Read 3 and press once' })
  await expect(read).toBeEnabled()
  await page.locator('#waits details[open] .press').click()
  await expect(read).toBeDisabled()
  answer.resolve(done)
  await expect(page.locator('#waits details[open]').getByRole('heading', { name: /^Done, / })).toBeVisible()
  await expect(several(page).getByRole('button', { name: 'Read 2 and press once' })).toBeEnabled()
  await expect(several(page).getByRole('checkbox')).toHaveCount(3)
  expect(company.sent).toHaveLength(1)
})

test('a key held down opens the question for several and answers nothing', async ({ company, page }) => {
  three(company)
  await company.open('/#waits')
  await several(page).getByLabel('All of them').check()
  await several(page).getByRole('button', { name: 'Read 3 and press once' }).focus()
  await page.keyboard.down('Enter')
  await expect(question(page)).toBeVisible()
  await question(page).getByRole('button', { name: 'Yes: run all 3' }).focus()
  for (let repeat = 0; repeat < 3; repeat++) await page.keyboard.down('Enter')
  await expect(question(page)).toBeVisible()
  expect(company.sent).toEqual([])
})

test('some are chosen, in the order of the list; one that changes is chosen no longer', async ({ company, page }) => {
  three(company)
  await company.open('/#waits')
  await several(page).getByLabel('Order new paper').check()
  await several(page).getByLabel('Offer delivery on Sundays?').check()
  await several(page).getByRole('button', { name: 'Read 2 and press once' }).click()
  await expect(question(page).locator('ol > li')).toHaveCount(2)
  await expect(question(page).locator('ol > li').first()).toContainText('Offer delivery')
  company.answers['page.waits']!.items[0].stand = { is: 'ready', ...start('testnet', 'dd') }
  company.move('waits')
  await expect(question(page)).toBeHidden()
  await expect(several(page)).toContainText('Offer delivery on Sundays?: changed, and no longer chosen.')
  await expect(several(page).getByLabel('Offer delivery on Sundays?')).not.toBeChecked()
  await expect(several(page).getByLabel('Order new paper')).toBeChecked()
  expect(company.sent).toEqual([])
})

test('a list that stopped offers what its item allows, and each way names the item', async ({ company, page }, info) => {
  three(company)
  await company.open('/#waits')
  const stopped = { is: 'stopped' as const, at: AT, item: 2 }
  const ways = several(page).locator('.here').getByRole('button')
  lists(company, pressed(stopped, done, { is: 'unanswered', at: AT, link: RUN }, listed))
  await expect(ways).toHaveText(['Leave it, run the rest', 'End the list'])
  lists(company, pressed(stopped, done, { is: 'failed', at: AT, why: 'A check is red.', link: RUN, next: READY[2] }, listed))
  await expect(ways).toHaveText(['Go on with it', 'Leave it, run the rest', 'End the list'])
  await expect(several(page).locator('.here')).toContainText('A check is red.')
  await expect(several(page).locator('.here')).toContainText('Networkmainnet')
  await page.screenshot({ path: info.outputPath('stopped.png') })
  company.press = ({ send }) => pressed(send === 'end' ? { is: 'ended', at: AT } : { is: 'runs' }, done, listed, listed)
  await ways.first().dblclick()
  await question(page).getByRole('button', { name: 'Yes: Start the workflow' }).click()
  await expect(several(page)).toContainText('it runs')
  await several(page).getByRole('button', { name: 'Start no more of it' }).click()
  await expect(several(page)).toContainText('it has ended')
  lists(company, pressed({ is: 'stopped', at: '2026-05-04T11:30:00Z', item: 2 }, done, { is: 'unanswered', at: AT, link: RUN }, listed))
  await ways.first().click()
  await expect(several(page)).toContainText('it runs')
  expect(company.sent).toEqual([
    { send: 'go_on', list: 4, press: { item: 2, mark: 'bb', again: true } },
    { send: 'end', list: 4 },
    { send: 'skip', list: 4, item: 2 },
  ])
})

test('the focus on a way to go on never passes to one for something else', async ({ company, page }) => {
  three(company)
  company.press = () => pressed({ is: 'runs' }, done, listed, listed)
  await company.open('/#waits')
  const failed = (next: Ready): Stand => ({ is: 'failed', at: AT, why: 'A check is red.', link: RUN, next })
  lists(company, pressed({ is: 'stopped', at: AT, item: 1 }, failed(READY[1]), listed, listed))
  const on = several(page).getByRole('button', { name: 'Go on with it' })
  await on.focus()
  lists(company, pressed({ is: 'stopped', at: AT, item: 3 }, done, done, failed(READY[3])))
  await expect(several(page).locator('.here')).toContainText('Networkbackup')
  await expect(on).not.toBeFocused()
  await page.keyboard.press('Space')
  expect(company.sent).toEqual([])
  await on.click()
  await expect(several(page)).toContainText('it runs')
  expect(company.sent).toEqual([{ send: 'go_on', list: 4, press: { item: 3, mark: 'cc', again: false } }])
})

test('without an answer the items say what started, and nothing is sent twice', async ({ company, page }) => {
  three(company)
  company.ask = () => undefined
  await company.open('/#waits')
  await several(page).getByLabel('All of them').check()
  const press = several(page).getByRole('button', { name: 'Read 3 and press once' })
  await press.click()
  await expect(several(page)).toContainText('The question for these has no answer now.')
  three(company)
  await press.click()
  company.press = () => {
    company.answers['page.waits']!.lists = [pressed({ is: 'runs' }, listed, listed, listed)]
    for (const item of company.answers['page.waits']!.items) item.stand = listed
    return undefined
  }
  await question(page).getByRole('button', { name: 'Yes: run all 3' }).click()
  await expect(several(page)).toContainText('0 of 3 done, it runs')
  await expect(several(page).getByRole('checkbox')).toHaveCount(0)
  expect(company.sent).toHaveLength(1)
})

test('what is chosen stays when one answer fails', async ({ company, page }) => {
  three(company)
  await company.open('/#waits')
  await several(page).getByLabel('Order new paper').check()
  const answer = company.answers['page.waits']
  delete company.answers['page.waits']
  company.move('waits')
  await expect(several(page).getByRole('checkbox')).toHaveCount(0)
  company.answers['page.waits'] = answer
  company.move('waits')
  await expect(several(page).getByLabel('Order new paper')).toBeChecked()
  await expect(several(page).getByRole('checkbox', { checked: true })).toHaveCount(1)
})

test('a no leads the focus back to the button that asked', async ({ company, page }) => {
  three(company)
  await company.open('/#waits')
  await several(page).getByLabel('Order new paper').check()
  const press = several(page).getByRole('button', { name: 'Read 1 and press once' })
  await press.press('Enter')
  await question(page).getByRole('button', { name: 'No' }).press('Enter')
  await expect(question(page)).toBeHidden()
  await expect(press).toBeFocused()
})

test('a long word in what is asked stays inside a phone, in the choice and in the question', async ({ company, page }) => {
  await page.setViewportSize({ width: 360, height: 800 })
  three(company)
  company.answers['page.waits']!.items[1].what = 'Publish .github/workflows/publish_release_to_production.yml?'
  await company.open('/#waits')
  await several(page).getByLabel('All of them').check()
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(360)
  await several(page).getByRole('button', { name: 'Read 3 and press once' }).click()
  const yes = (await question(page).getByRole('button', { name: 'Yes: run all 3' }).boundingBox())!
  expect(yes.x + yes.width).toBeLessThan(360)
})
