import type { Said, Talk } from '../answers.js'
import { joined } from '../talk.js'
import { expect, test } from './open.js'

const garden = /^Garden shop/

const said = (n: number): Said => ({ place: `p${n}`, day: '2026-05-01', at: null, kind: 'said', text: `Sentence ${n}`, settled: [] })
/** The sentences from the newest number down to the oldest. */
const page = (newest: number, oldest: number, next: string | null = null): Talk => ({
  entries: Array.from({ length: newest - oldest + 1 }, (_, i) => said(newest - i)),
  next,
  hidden: 0,
})

test('the card opens the talk: what waits above, what was said below, the newest last', async ({ company, page }, info) => {
  await page.clock.setFixedTime('2026-05-04T12:00:00Z')
  await company.open()
  await page.getByRole('button', { name: garden }).click()
  await page.getByRole('button', { name: 'What was said' }).click()
  const talk = page.getByRole('dialog', { name: 'Garden shop' })
  await expect(talk).toContainText('At work: dev-1')
  await expect(talk.locator('.ask h3')).toHaveText(['Offer delivery on Sundays?', 'Merge the calendar'])
  await expect(talk.locator('.ask').first()).toContainText('We advise: yes')
  await expect(talk.locator('li > p:first-child')).toHaveText([
    'I want a shop for seeds.',
    'They pay at the door.\nNo card, no account.',
    'When can I see the calendar?',
    'The calendar is ready: acme/site/pull/12 has it.',
    'Print the day on the bill too.',
  ])
  await expect(talk.locator('.settled')).toHaveText(['DecisionCustomers pay at the door.', 'Decision, replaced by P-0002P-0001, not shown here'])
  await expect(talk.locator('.log h3')).toHaveText(['1 May', '2 May', '4 May'])
  await expect(talk.getByText('Read by lead-1')).toBeVisible()
  await expect(talk.getByText('Not read yet by lead-1')).toBeInViewport()
  expect(company.queries['page.talk']).toBe('?task=T-0001')
  expect(await page.evaluate(() => document.documentElement.scrollWidth > innerWidth)).toBe(false)
  await page.screenshot({ path: info.outputPath('talk.png') })
  await page.goBack()
  await expect(page.getByRole('dialog', { name: 'Garden shop' })).toContainText('18 of 25 pieces done')
  await expect(page.locator('#talk')).toBeHidden()
})

test('a sentence says what its reader waits for', async ({ company, page }) => {
  await page.clock.setFixedTime('2026-05-04T12:00:00Z')
  const [first, , second] = company.answers['page.talk']!.entries
  if (first.kind !== 'word' || second.kind !== 'word') throw new Error('two words stand there')
  Object.assign(first.readers[0], { read: true, until: 'https://github.com/acme/site/pull/12' })
  second.readers[0].until = '2026-05-05T10:00:00+00:00'
  await company.open('/#talk/T-0001')
  const talk = page.locator('#talk')
  await expect(talk).toContainText('Read by lead-1, waits for https://github.com/acme/site/pull/12')
  await expect(talk).toContainText(/Read by lead-1, waits until 5 May, \d\d:00/)
})

test('a step leads to its place on the list', async ({ company, page }) => {
  await company.open('/#talk/T-0001')
  await page.locator('#talk .ask').nth(1).getByRole('link').click()
  await expect(page).toHaveURL('http://page.test/#waits/2')
  await expect(page.locator('#talk')).toBeHidden()
  await expect(page.locator('#waits-2')).toHaveAttribute('open')
})

test('two steps stand open and the rest behind a press', async ({ company, page }) => {
  const { items } = company.answers['page.waits']!
  items.push(...[11, 12].map((n) => ({ ...structuredClone(items[0]), n, what: `Question ${n}` })))
  await company.open('/#talk/T-0001')
  const asks = page.locator('#talk .ask')
  await expect(asks).toHaveCount(4)
  await expect(asks.nth(2)).toBeHidden()
  await page.getByText('2 more wait on you').click()
  await expect(asks.nth(3)).toBeVisible()
  company.move('store')
  await expect.poll(() => company.reads()).toContain('page.talk')
  await expect(asks.nth(3)).toBeVisible()
})

test('it closes by the keyboard, and an address with a talk opens it', async ({ company, page }) => {
  await company.open('/#talk/T-0002')
  await expect(page.getByRole('dialog', { name: 'Bus times' })).toContainText('When can I see the calendar?')
  await page.keyboard.press('Escape')
  await expect(page.locator('#talk')).toBeHidden()
  await expect(page).toHaveURL('http://page.test/')
  await expect(page.locator('#talk li')).toHaveCount(0)
})

test('a new sentence comes in by itself, and markup in it shows as text', async ({ company, page }) => {
  await company.open('/#talk/T-0001')
  const lines = page.locator('#talk li > p:first-child')
  await expect(lines).toHaveCount(5)
  const text = '<img src=x onerror=alert(1)><b>Seeds</b>'
  company.answers['page.talk']!.entries.unshift({ ...said(9), text })
  company.move('mail')
  await expect(lines).toHaveCount(6)
  await expect(page.locator('#talk').getByText(text)).toBeVisible()
})

test('older sentences come by a press, and the reader keeps his place', async ({ company, page: tab }) => {
  company.answers['page.talk'] = page(90, 41, 'p41')
  await company.open('/#talk/T-0001')
  const log = tab.getByRole('region', { name: 'What was said' })
  await expect(log.getByText('Sentence 90')).toBeInViewport()
  const first = log.getByText('Sentence 41', { exact: true })
  await first.scrollIntoViewIfNeeded()
  const before = await first.boundingBox()
  company.answers['page.talk'] = page(40, 1)
  await log.getByRole('button', { name: 'Earlier' }).evaluate((button: HTMLElement) => button.click())
  await expect(log.locator('li')).toHaveCount(90)
  expect(company.queries['page.talk']).toBe('?task=T-0001&before=p41')
  await expect(log.getByRole('button', { name: 'Earlier' })).toHaveCount(0)
  // The button over them went.
  expect(Math.abs((await first.boundingBox())!.y - before!.y)).toBeLessThan(80)
  await expect(first).toBeInViewport()
})

test('new entries go before those that are held', () => {
  const held = page(90, 1)
  expect(joined(page(92, 43, 'p43'), held)).toEqual(page(92, 1))
  // So many new ones that a gap would stand between them.
  expect(joined(page(200, 151, 'p151'), held)).toEqual(page(200, 151, 'p151'))
})

test('a talk without an answer says so and is read again', async ({ company, page }) => {
  const { 'page.talk': talk } = company.answers
  delete company.answers['page.talk']
  await company.open('/#talk/T-0001')
  await expect(page.locator('#talk')).toContainText('The talk has no answer now.')
  company.answers['page.talk'] = talk
  await page.getByRole('button', { name: 'Read again' }).click()
  await expect(page.locator('#talk li')).toHaveCount(5)
  // What was read stays when a later answer does not come.
  delete company.answers['page.talk']
  company.reads()
  company.move('mail')
  await expect.poll(() => company.reads()).toContain('page.talk')
  await expect(page.locator('#talk li')).toHaveCount(5)
})

test('a script that does not load says so', async ({ company, page }) => {
  await company.open()
  await expect(page.locator('#read')).toContainText('Read at')
  await page.route('**/talk.js', (route) => route.abort())
  await page.evaluate(() => { location.hash = 'talk/T-0001' })
  await expect(page.locator('#talk')).toContainText('The talk did not load.')
  await page.unroute('**/talk.js')
  await page.getByRole('button', { name: 'Load the page again' }).click()
  await expect(page.locator('#talk li')).toHaveCount(5)
})

test('what may be shown has changed: the talk goes with the rest', async ({ company, page }) => {
  await company.open('/#talk/T-0001')
  await expect(page.locator('#talk li')).toHaveCount(5)
  company.answers['page.tasks']!.tasks.shift()
  company.move('unnamed')
  await expect(page.locator('#talk')).toBeHidden()
  await expect(page.locator('#talk li')).toHaveCount(0)
})

test.describe('nine hours ahead', () => {
  test.use({ timezoneId: 'Asia/Tokyo' })

  test('a sentence stands under the day of its own time', async ({ company, page: tab }) => {
    const moments = ['2026-05-04T23:30:00+00:00', '2026-05-04T03:00:00+00:00']
    const entries = moments.map((at, i) => ({ ...said(2 - i), at, day: '2026-05-04' }))
    company.answers['page.talk'] = { entries, next: null, hidden: 0 }
    await company.open('/#talk/T-0001')
    await expect(tab.locator('#talk .log h3')).toHaveText(['4 May', '5 May'])
  })
})

test('the keyboard keeps its place when a sentence comes in', async ({ company, page: tab }) => {
  const talk = page(9, 5, 'p5')
  Object.assign(talk.entries[2], { text: 'See https://github.com/acme/site/pull/12' })
  company.answers['page.talk'] = talk
  await company.open('/#talk/T-0001')
  const lines = tab.locator('#talk .log li')
  const earlier = tab.getByRole('button', { name: 'Earlier' })
  const link = lines.getByRole('link')
  for (const [n, place] of [earlier, link].entries()) {
    await place.focus()
    talk.entries.unshift(said(10 + n))
    company.move('mail')
    await expect(lines).toHaveCount(6 + n)
    await expect(place).toBeFocused()
  }
  company.answers['page.talk'] = page(4, 1, 'p1')
  await earlier.press('Enter')
  await expect(lines).toHaveCount(11)
  await expect(earlier).toBeFocused()
})
