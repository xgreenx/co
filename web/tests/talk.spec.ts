import type { Locator, Page } from '@playwright/test'
import type { Said, Talk } from '../answers.js'
import { joined } from '../talk.js'
import { type Company, expect, stopAt, test } from './open.js'

const said = (n: number): Said => ({ place: `p${n}`, day: '2026-05-01', at: null, kind: 'said', text: `Sentence ${n}`, settled: [] })
/** The sentences from the newest number down to the oldest. */
const page = (newest: number, oldest: number, next: string | null = null): Talk => ({
  entries: Array.from({ length: newest - oldest + 1 }, (_, i) => said(newest - i)),
  next,
  hidden: 0,
})

/** The card of a task with its talk open. */
async function opened(company: Company, page: Page, task = 'T-0001') {
  await company.open(`/#task/${task}`)
  await page.getByRole('button', { name: /^Chat/ }).click()
  return page.locator('#card .talk')
}

test('the chat opens over the card with all that was said, the newest last', async ({ company, page }, info) => {
  await page.clock.setFixedTime('2026-05-04T12:00:00Z')
  await company.open('/#task/T-0001')
  const talk = page.locator('#card .talk')
  const chat = page.getByRole('button', { name: 'Chat, 2 questions wait on you' })
  await expect(chat).toHaveText('2')
  await expect(talk).toHaveCount(0)
  await chat.click()
  await expect(talk.locator('li > p:first-child')).toHaveText([
    'I want a shop for seeds.',
    'They pay at the door.\nNo card, no account.',
    'When can I see the calendar?',
    'The calendar is ready: acme/site/pull/12 has it.',
    'Print the day on the bill too.',
  ])
  await expect(talk.locator('.settled')).toHaveText(['Decision, replaced by P-0002P-0001, not shown here', 'DecisionCustomers pay at the door.'])
  await expect(talk.locator('.log h3')).toHaveText(['1 May', '2 May', '4 May'])
  await expect(talk.getByText('Read by lead-1')).toBeAttached()
  await expect(talk.getByText('Not read yet by lead-1')).toBeAttached()
  expect(company.queries['page.talk']).toBe('?task=T-0001')
  expect(await page.evaluate(() => document.documentElement.scrollWidth > innerWidth)).toBe(false)
  await page.screenshot({ path: info.outputPath('talk.png') })
  await page.getByRole('button', { name: 'Back' }).click()
  await expect(talk).toBeHidden()
  await expect(chat).toBeFocused()
})

test('a sentence says what its reader waits for', async ({ company, page }) => {
  await page.clock.setFixedTime('2026-05-04T12:00:00Z')
  const [first, , second] = company.answers['page.talk']!.entries
  if (first.kind !== 'word' || second.kind !== 'word') throw new Error('two words stand there')
  Object.assign(first.readers[0], { read: true, until: 'https://github.com/acme/site/pull/12' })
  second.readers[0].until = '2026-05-05T10:00:00+00:00'
  const talk = await opened(company, page)
  await expect(talk).toContainText('Read by lead-1, waits for https://github.com/acme/site/pull/12')
  await expect(talk).toContainText(/Read by lead-1, waits until 5 May, \d\d:00/)
})

test('the card of another task shows its own talk alone', async ({ company, page }) => {
  const talk = await opened(company, page)
  await expect(talk.locator('li:is(.yours, .theirs)')).toHaveCount(5)
  company.answers['page.talk'] = { entries: [{ ...said(1), text: 'Where do the buses stop?' }], next: null, hidden: 0 }
  await page.evaluate(() => { location.hash = 'task/T-0002' })
  await expect(page.getByRole('dialog', { name: 'Bus times' })).toBeVisible()
  await expect(talk.locator('li > p:first-child')).toHaveText(['Where do the buses stop?'])
  expect(company.queries['page.talk']).toBe('?task=T-0002')
})

test('a new sentence comes in by itself, and markup in it shows as text', async ({ company, page }) => {
  await opened(company, page)
  const lines = page.locator('#card .log li > p:first-child')
  await expect(lines).toHaveCount(5)
  const text = '<img src=x onerror=alert(1)><b>Seeds</b>'
  company.answers['page.talk']!.entries.unshift({ ...said(9), text })
  company.move('mail')
  await expect(lines).toHaveCount(6)
  await expect(page.locator('#card').getByText(text)).toBeVisible()
})

test('older sentences come by a press, and the reader keeps his place', async ({ company, page: tab }) => {
  // Without an open question the chat opens at its end.
  Object.assign(company.answers['page.waits']!, { items: [], blocked: [] })
  company.answers['page.talk'] = page(90, 41, 'p41')
  await opened(company, tab)
  const log = tab.getByRole('region', { name: 'What was said' })
  await expect(log.getByText('Sentence 90')).toBeInViewport()
  const first = log.getByText('Sentence 41', { exact: true })
  await first.scrollIntoViewIfNeeded()
  const before = await first.boundingBox()
  company.answers['page.talk'] = page(40, 1)
  await log.getByRole('button', { name: 'Earlier' }).evaluate((button: HTMLElement) => button.click())
  await expect(log.locator('li:is(.yours, .theirs)')).toHaveCount(90)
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
  await page.clock.install({ time: '2026-05-04T12:00:00Z' })
  const { 'page.talk': talk } = company.answers
  delete company.answers['page.talk']
  await opened(company, page)
  await expect(page.locator('#card')).toContainText('The talk has no answer now.')
  // Else the page reads it again by itself, and the button is gone before the press.
  await stopAt(page, '2026-05-04T12:01:00Z', 'page.talk')
  await expect(page.locator('#card')).toContainText('The talk has no answer now.')
  company.answers['page.talk'] = talk
  await page.getByRole('button', { name: 'Read again' }).click()
  await expect(page.locator('#card .log li:is(.yours, .theirs)')).toHaveCount(5)
  await page.clock.resume()
  // What was read stays when a later answer does not come.
  delete company.answers['page.talk']
  company.reads()
  company.move('mail')
  await expect.poll(() => company.reads()).toContain('page.talk')
  await expect(page.locator('#card .log li:is(.yours, .theirs)')).toHaveCount(5)
})

test('a script that does not load says so', async ({ company, page }) => {
  await company.open()
  await expect(page.locator('#read')).toContainText('Read at')
  await page.route('**/talk.js', (route) => route.abort())
  await page.evaluate(() => { location.hash = 'task/T-0001' })
  await expect(page.locator('#card')).toContainText('The card did not load.')
  await page.unroute('**/talk.js')
  await page.getByRole('button', { name: 'Load the page again' }).click()
  await expect(page.locator('#card')).toContainText('18 of 25 pieces done')
})

test('what may be shown has changed: the talk goes with the rest', async ({ company, page }) => {
  await opened(company, page)
  await expect(page.locator('#card .log li:is(.yours, .theirs)')).toHaveCount(5)
  company.answers['page.tasks']!.tasks.shift()
  company.move('unnamed')
  await expect(page.locator('#card')).toBeHidden()
  await expect(page.locator('#card .log li:is(.yours, .theirs)')).toHaveCount(0)
})

/** Break: leave the card that stands while the tasks are read anew. */
test('what may be shown has changed: no sentence stays while the answers are on their way', async ({ company, page }) => {
  await opened(company, page)
  await expect(page.locator('#card .log li:is(.yours, .theirs)')).toHaveCount(5)
  company.held['page.tasks'] = company.held['page.talk'] = new Promise(() => {})
  company.move('unnamed')
  await expect(page.locator('#card')).toContainText('Reading the task…')
  await expect(page.locator('#card li')).toHaveCount(0)
  await expect(page.locator('#card')).not.toContainText('Garden shop')
})

/** Break: leave the card that stands while the tasks are read anew. */
test('what may be shown has changed: an earlier sentence goes too', async ({ company, page: tab }) => {
  company.answers['page.talk'] = page(90, 41, 'p41')
  await opened(company, tab)
  const log = tab.locator('#card .log')
  await expect(log.getByText('Sentence 90')).toBeVisible()
  company.answers['page.talk'] = page(40, 1)
  await log.getByRole('button', { name: 'Earlier' }).click()
  await expect(log.getByText('Sentence 5', { exact: true })).toHaveCount(1)
  company.answers['page.talk'] = page(90, 41)
  company.move('unnamed')
  await expect(log.getByText('Sentence 5', { exact: true })).toHaveCount(0)
  await tab.getByRole('button', { name: /^Chat/ }).click()
  await expect(log.getByText('Sentence 90')).toBeVisible()
  await expect(log.getByText('Sentence 5', { exact: true })).toHaveCount(0)
})

test.describe('nine hours ahead', () => {
  test.use({ timezoneId: 'Asia/Tokyo' })

  test('a sentence stands under the day of its own time', async ({ company, page: tab }) => {
    const moments = ['2026-05-04T23:30:00+00:00', '2026-05-04T03:00:00+00:00']
    const entries = moments.map((at, i) => ({ ...said(2 - i), at, day: '2026-05-04' }))
    company.answers['page.talk'] = { entries, next: null, hidden: 0 }
    await opened(company, tab)
    await expect(tab.locator('#card .log h3')).toHaveText(['4 May', '5 May'])
  })
})

test('the keyboard keeps its place when a sentence comes in', async ({ company, page: tab }) => {
  const talk = page(9, 5, 'p5')
  Object.assign(talk.entries[2], { text: 'See https://github.com/acme/site/pull/12' })
  company.answers['page.talk'] = talk
  await opened(company, tab)
  const lines = tab.locator('#card .log li:is(.yours, .theirs)')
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

const about = (company: Company) => company.sent.flatMap((sent) => (sent.send === 'word' ? [sent] : []))

/** The talk of a task in a company that writes each word down, with the field below it. */
async function writing(company: Company, page: Page) {
  company.press = (sent) => {
    if (sent.send === 'ask') return { ask: { sentence: 'About Garden shop: a line', mark: 'c4' } }
    if (sent.send === 'word') return { said: { id: 'W-0009', sentence: 'About Garden shop: a line', undoable: false } }
  }
  const talk = await opened(company, page)
  return { talk, text: talk.getByRole('textbox', { name: 'Write here' }), send: talk.getByRole('button', { name: 'Send', exact: true }) }
}

test('what is typed below the talk goes out about its task, and the talk is read anew', async ({ company, page }, info) => {
  const { talk, text, send } = await writing(company, page)
  await expect(talk.locator('.log > ul > li:is(.yours, .theirs)').last()).toContainText('Print the day')
  await expect(send).toBeDisabled()
  await text.fill('The button is off')
  const picker = page.waitForEvent('filechooser')
  await talk.getByRole('button', { name: 'Add files' }).click()
  await (await picker).setFiles({ name: 'notes.txt', mimeType: 'text/plain', buffer: Buffer.from('a line') })
  await expect(talk.locator('.field li')).toContainText('6 bytes')
  await page.screenshot({ path: info.outputPath('write.png') })
  const said = company.answers['page.talk']
  if (!said) throw new Error('no talk')
  said.entries.unshift({ place: 'g', day: '2026-05-04', at: '2026-05-04T10:00:00Z', kind: 'word', id: 'W-0009', text: 'The button is off', task: 'T-0001', readers: [], settled: [] })
  await send.click()
  await expect(talk.locator('.log > ul > li:is(.yours, .theirs)').last()).toContainText('The button is off')
  await expect(text).toHaveValue('')
  await expect(talk.locator('.field li')).toHaveCount(0)
  expect(about(company)).toMatchObject([{ word: { says: 'about', task: 'T-0001', text: 'The button is off' }, files: [{ sum: 's1', name: 'notes.txt' }], mark: 'c4' }])
  expect(await page.evaluate(() => document.documentElement.scrollWidth > innerWidth)).toBe(false)
})

test('a line without an answer goes again as the same one, and a refused one stays', async ({ company, page }) => {
  const { talk, text, send } = await writing(company, page)
  const written = company.press
  company.press = (sent) => (sent.send === 'ask' ? { refused: 'That holds a credential.' } : undefined)
  await text.fill('A line')
  await send.click()
  await expect(talk).toContainText('That holds a credential.')
  await expect(text).toHaveValue('A line')
  await expect(text).toBeFocused()
  company.press = (sent) => (sent.send === 'ask' ? written(sent) : undefined)
  await send.click()
  await expect(talk).toContainText('Sent again, it still counts once.')
  await expect(text).toBeDisabled()
  company.press = written
  await talk.getByRole('button', { name: 'Send it again' }).click()
  await expect(text).toHaveValue('')
  const [first, second] = about(company)
  expect(second).toEqual(first)
})

// Break: look for the focus outside the field alone.
test('a line refused at once keeps the keyboard in its field', async ({ company, page }) => {
  // The answer is there before the browser drops the focus of the disabled button.
  await page.addInitScript(() => {
    const real = window.fetch
    window.fetch = (to, how) => (to === '/press' ? Promise.resolve(Response.json({ refused: 'That holds a credential.' })) : real(to, how))
  })
  const { talk, text, send } = await writing(company, page)
  await text.fill('A line')
  await send.focus()
  await send.press('Enter')
  await expect(talk).toContainText('That holds a credential.')
  await expect(text).toBeFocused()
})

test('a line that was not sent waits in its own talk', async ({ company, page }) => {
  const { talk, text } = await writing(company, page)
  await text.fill('Half a line')
  await page.evaluate(() => (location.hash = '#task/T-0002'))
  await page.getByRole('button', { name: /^Chat/ }).click()
  await expect(text).toHaveValue('')
  await page.evaluate(() => (location.hash = '#task/T-0001'))
  await page.getByRole('button', { name: /^Chat/ }).click()
  await expect(text).toHaveValue('Half a line')
  await expect(talk.getByRole('textbox')).toHaveCount(1)
})

// Break: make a talk of its own for each card.
test('a line that was not sent is there again once the card was closed', async ({ company, page }) => {
  const { talk, text, send } = await writing(company, page)
  await text.fill('Half a line')
  await page.keyboard.press('Escape')
  await page.keyboard.press('Escape')
  await expect(page.locator('#card')).toBeHidden()
  await page.evaluate(() => (location.hash = '#task/T-0001'))
  await page.getByRole('button', { name: /^Chat/ }).click()
  await expect(text).toHaveValue('Half a line')
  await expect(talk.getByRole('textbox')).toHaveCount(1)
  await send.click()
  await expect(text).toHaveValue('')
  expect(about(company)).toMatchObject([{ word: { text: 'Half a line' } }])
})

test('the Enter key sends at a computer and makes a new line on a phone', async ({ company, page, isMobile }) => {
  const { text } = await writing(company, page)
  await text.fill('One')
  await text.press('Shift+Enter')
  await text.pressSequentially('two')
  expect(company.sent).toEqual([])
  await text.press('Enter')
  if (isMobile) return expect(text).toHaveValue('One\ntwo\n')
  await expect(text).toHaveValue('')
  expect(about(company)).toMatchObject([{ word: { text: 'One\ntwo' } }])
})

/** Breaks: leave the questions out of the chat; put them at its end; open at the newest sentence. */
test('the chat opens at the question that waits longest, with its buttons', async ({ company, page }, info) => {
  await page.clock.setFixedTime('2026-05-04T12:00:00Z')
  const at = (n: number, hour: string): Said => ({ ...said(n), day: '2026-05-04', at: `2026-05-04T${hour}:00Z` })
  const [older, newer] = [Array.from({ length: 30 }, (_, i) => at(30 - i, '08:00')), Array.from({ length: 30 }, (_, i) => at(60 - i, '11:00'))]
  company.answers['page.talk'] = { entries: [...newer, ...older], next: null, hidden: 0 }
  const talk = await opened(company, page)
  const [first, second] = [talk.locator('.asked').nth(0), talk.locator('.asked').nth(1)]
  await expect(first).toContainText('Offer delivery on Sundays?')
  await expect(second).toContainText('Merge the calendar')
  await expect(first.locator('.what')).toBeInViewport({ ratio: 1 })
  await expect(first.getByRole('button', { name: 'Answer: yes' })).toBeInViewport()
  const top = (one: Locator) => one.evaluate((element) => element.getBoundingClientRect().top)
  await expect.poll(async () => Math.abs((await top(first)) - (await top(talk.locator('.log'))))).toBeLessThan(4)
  await page.screenshot({ path: info.outputPath('asked.png') })
  await expect(talk.getByText('Sentence 60', { exact: true })).not.toBeInViewport()
  const lines = await talk.locator('.log > ul > li > :first-child').allTextContents()
  expect(lines.slice(29, 33)).toEqual([
    'Sentence 30',
    expect.stringContaining('Offer delivery on Sundays?'),
    expect.stringContaining('Merge the calendar'),
    'Sentence 31',
  ])
  company.move('mail')
  await expect(first.locator('.what')).toBeInViewport({ ratio: 1 })
})
