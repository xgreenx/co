import type { Page } from '@playwright/test'
import { expect, test, type Company } from './open.js'

const edge = (page: Page) => page.locator('#needs')
const row = (page: Page) => page.locator('dialog.row')
const front = (page: Page) => page.locator('.slot.front')
const title = (page: Page) => front(page).locator('h2')
const along = (page: Page) => row(page).getByRole('navigation')
const next = (page: Page) => along(page).getByRole('button', { name: 'The next one' })

/** Waits until the card called `name` stands in front, the row is still and takes a press. */
async function stands(page: Page, name: string) {
  await expect(title(page)).toHaveText(name)
  await expect(row(page).locator('.cards:not([inert], .moves)')).toBeVisible()
}

/** Waits until the opened page of the card in front has come up: a press before would shift the row under it. */
const risen = (page: Page) => expect.poll(() => front(page).locator('.page').evaluate((one) => one.checkVisibility() && one.getAnimations().every(({ playState }) => playState === 'finished'))).toBe(true)

/** Takes what the list holds of these off it, as the company does once it is settled. */
function settle(company: Company, ...whats: string[]) {
  const waits = company.answers['page.waits']!
  waits.items = waits.items.filter(({ what }) => !whats.includes(what))
  waits.blockers = waits.blockers.filter(({ what }) => !whats.includes(what))
  company.move('waits')
}

/** A company that writes each answer down. */
function writes(company: Company) {
  company.press = (sent) => {
    if (sent.send === 'ask') return { ask: { sentence: 'Item 1: yes', mark: 'c4' } }
    if (sent.send === 'word') return { said: { id: 'W-0001', sentence: 'Item 1: yes', undoable: false } }
  }
}

/** Break: leave the row at a card where nothing waits, close it by itself, or say "nothing" while a thing without a task waits. */
test('an answer brings the next card, until nothing waits', async ({ company, page }, info) => {
  writes(company)
  const waits = company.answers['page.waits']!
  waits.hidden = 0
  waits.items = waits.items.filter(({ n }) => n !== 2)
  await company.open()
  await expect(edge(page)).toHaveText('3')
  await edge(page).click()
  await stands(page, 'Garden shop')
  await expect(along(page)).toContainText('3 wait for you')
  await page.screenshot({ path: info.outputPath('row.png') })
  await front(page).locator('.needs .advise').click()
  await expect(front(page).locator('.needs')).toContainText('You answered: yes')
  await expect(along(page)).toContainText('Done')
  await stands(page, 'Bus times')
  await expect(along(page)).toContainText('2 wait for you')
  settle(company, 'Offer delivery on Sundays?', 'Which town comes second?')
  await stands(page, 'Without a task')
  await expect(front(page).locator('.ask')).toHaveText([/Order new paper/])
  await page.waitForTimeout(600)
  await page.screenshot({ path: info.outputPath('rest.png') })
  settle(company, 'Order new paper')
  await expect(row(page)).toContainText('Nothing waits for you.')
  await expect(along(page)).toBeHidden()
  await page.waitForTimeout(2_500)
  await page.screenshot({ path: info.outputPath('nothing.png') })
  await row(page).getByRole('button', { name: 'Close' }).click()
  await expect(row(page)).toBeHidden()
  await expect(edge(page)).toBeHidden()
  await expect(page.locator('#count')).toBeEmpty()
  await expect(page.locator('.map-sun')).toHaveText('nothing waits on you')
})

/** Break: go on though he touched the card, or from every card that is done. */
test('a touch keeps an answered card, and the way back finds it', async ({ company, page }) => {
  writes(company)
  await page.clock.install({ time: '2026-05-04T12:00:00Z' })
  company.answers['page.waits']!.items.splice(1, 1)
  await company.open()
  await edge(page).click()
  await page.clock.runFor(1_000)
  await stands(page, 'Garden shop')
  const answer = () => front(page).locator('.needs')
  await answer().locator('.advise').click()
  await expect(answer()).toContainText('You answered: yes')
  await front(page).locator('h2').click()
  await page.clock.runFor(5_000)
  await stands(page, 'Garden shop')
  await answer().getByRole('button', { name: 'Change it' }).click()
  await answer().getByRole('button', { name: /^no/ }).click()
  await expect(answer()).toContainText('You answered: no')
  await page.clock.runFor(1_600)
  await expect(title(page)).toHaveText('Bus times')
  await page.clock.runFor(1_000)
  await stands(page, 'Bus times')
  await along(page).getByRole('button', { name: 'The one before' }).click()
  await expect(title(page)).toHaveText('Garden shop')
  await page.clock.runFor(5_000)
  await expect(answer().getByRole('button', { name: 'Change it' })).toBeVisible()
})

/** Break: count the cards in the words, or go on after the first of two answers. */
test('one task with two questions is one card, and the row goes on after the last', async ({ company, page }) => {
  writes(company)
  const waits = company.answers['page.waits']!
  waits.hidden = 0
  const [one] = waits.items
  waits.items = [one!, { ...structuredClone(one!), n: 8, mark: '8'.repeat(64), what: 'Sell bulbs too?' }]
  await company.open()
  await edge(page).click()
  await stands(page, 'Garden shop')
  await expect(along(page)).toContainText('3 wait for you')
  await expect(row(page).locator('.dots i')).toHaveCount(2)
  await front(page).locator('.needs .advise').click()
  await expect(front(page).locator('.needs')).toContainText('Sell bulbs too?')
  await expect(along(page)).toContainText('2 wait for you')
  await stands(page, 'Garden shop')
  await front(page).locator('.needs .advise').click()
  await stands(page, 'Bus times')
})

/** Break: leave a step that the browser took back. */
test('a step that is taken back on its way is taken again', async ({ company, page }) => {
  await company.open()
  await edge(page).click()
  await stands(page, 'Garden shop')
  await page.evaluate(() => {
    const cards = document.querySelector('.cards')!
    cards.addEventListener('scroll', () => cards.scrollTo({ left: 0, behavior: 'instant' }), { once: true })
    dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight' }))
  })
  await stands(page, 'Bus times')
})

/** Break: let a note say that the answer was written down, which he has to close. */
test('what has no task is answered in its place', async ({ company, page }) => {
  writes(company)
  settle(company, 'Offer delivery on Sundays?', 'Which town comes second?', 'Merge the calendar')
  await company.open()
  await edge(page).click()
  await stands(page, 'Without a task')
  await front(page).getByRole('button', { name: 'Another answer' }).click()
  const form = page.locator('dialog.say[open]')
  await form.locator('textarea').fill('From the mill')
  await form.getByRole('button', { name: 'Send' }).click()
  await expect(front(page)).toContainText('You answered: From the mill')
  await expect(form).toHaveCount(0)
})

/** Break: go on behind a form that is open. */
test('an open form holds the row', async ({ company, page }) => {
  writes(company)
  const waits = company.answers['page.waits']!
  waits.hidden = 0
  settle(company, 'Which town comes second?', 'Merge the calendar')
  await company.open()
  await edge(page).click()
  await stands(page, 'Garden shop')
  await along(page).getByRole('button', { name: 'The next one' }).click()
  await stands(page, 'Without a task')
  const form = page.locator('dialog.say[open]')
  await front(page).getByRole('button', { name: 'Another answer' }).click()
  await form.locator('textarea').fill('From the mill')
  settle(company, 'Order new paper')
  await expect(along(page)).toContainText('Done')
  await page.waitForTimeout(2_500)
  await expect(title(page)).toHaveText('Without a task')
  await form.getByRole('button', { name: 'Not now' }).click()
  await stands(page, 'Garden shop')
  await expect(form).toHaveCount(0)
})

/** Break: glide again each time a step gets lost. */
test('a glide that never starts still brings the next card', async ({ company, page }) => {
  await company.open()
  await page.evaluate(() => {
    const goes = Element.prototype.scrollIntoView
    Element.prototype.scrollIntoView = function (how) {
      if (typeof how !== 'object' || how.behavior !== 'smooth') goes.call(this, how)
    }
  })
  await edge(page).click()
  await stands(page, 'Garden shop')
  await along(page).getByRole('button', { name: 'The next one' }).click()
  await stands(page, 'Bus times')
})

/** Break: leave out the last card, or let a button have the focus first. */
test('the keys go along the row, and close it', async ({ company, page }) => {
  await company.open()
  await expect(edge(page)).toHaveText('5')
  await edge(page).focus()
  await page.keyboard.press('Enter')
  await stands(page, 'Garden shop')
  await expect(title(page)).toBeFocused()
  await page.keyboard.press('ArrowRight')
  await page.keyboard.press('ArrowRight')
  await stands(page, 'Without a task')
  await expect(front(page)).toContainText('1 more waits whose words are not shown here.')
  await expect(next(page)).toBeDisabled()
  await page.keyboard.press('ArrowLeft')
  await stands(page, 'Bus times')
  await page.keyboard.press('Escape')
  await expect(row(page)).toBeHidden()
  await page.goto('http://page.test/#task/T-0001')
  await expect(page.locator('#card').getByRole('heading', { name: 'Garden shop' })).toBeVisible()
  await expect(row(page)).toBeHidden()
})

/** Break: make a card anew when he comes back to it, or let the arrows of a text move the row. */
test('words typed on a card are there when he comes back', async ({ company, page }) => {
  await company.open()
  await edge(page).click()
  await expect(title(page)).toBeFocused()
  await front(page).getByRole('button', { name: /^Chat/ }).click()
  await risen(page)
  await front(page).locator('textarea').fill('Only from June on')
  await page.keyboard.press('ArrowLeft')
  await page.keyboard.press('ArrowRight')
  await expect(front(page).locator('textarea')).toBeVisible()
  await next(page).click()
  await stands(page, 'Bus times')
  await front(page).getByRole('button', { name: /^Chat/ }).click()
  await expect(front(page).locator('textarea')).toHaveValue('')
  await along(page).getByRole('button', { name: 'The one before' }).click()
  await stands(page, 'Garden shop')
  await front(page).getByRole('button', { name: /^Chat/ }).click()
  await expect(front(page).locator('textarea')).toHaveValue('Only from June on')
})

/** Break: let the log of the chat keep a sideways touch for itself. */
test('a swipe goes to the next card, also over an open chat', async ({ company, page, isMobile }) => {
  test.skip(!isMobile, 'a finger')
  await company.open()
  await edge(page).click()
  await expect(title(page)).toBeFocused()
  const cdp = await page.context().newCDPSession(page)
  const swipe = async (from: number, to: number) => {
    await cdp.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x: from, y: 420 }] })
    for (let i = 1; i <= 12; i++) await cdp.send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: [{ x: from + ((to - from) * i) / 12, y: 420 }] })
    await cdp.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] })
  }
  await swipe(330, 90)
  await stands(page, 'Bus times')
  await swipe(90, 330)
  await stands(page, 'Garden shop')
  await front(page).getByRole('button', { name: /^Chat/ }).click()
  await expect(front(page).locator('.log')).toBeVisible()
  await swipe(330, 90)
  await stands(page, 'Bus times')
})

test('two fingers on a trackpad pull the next card, and a click on its edge brings it', async ({ company, page, isMobile }) => {
  test.skip(isMobile, 'a Mac')
  await company.open()
  await edge(page).click()
  await expect(title(page)).toBeFocused()
  const box = (await front(page).boundingBox())!
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2)
  await page.mouse.wheel(400, 0)
  await stands(page, 'Bus times')
  await page.locator('.slot').first().click({ position: { x: 200, y: 300 } })
  await stands(page, 'Garden shop')
})

/** Break: glide in spite of the setting, or leave the glass on the cards beside. */
test('only the card in front has live glass, and with movement off none glides', async ({ company, page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' })
  await company.open()
  await edge(page).click()
  await expect(title(page)).toBeFocused()
  const glass = (at: number) => page.locator('.slot').nth(at).locator('.tile').first().evaluate((one) => getComputedStyle(one).backdropFilter || getComputedStyle(one).getPropertyValue('-webkit-backdrop-filter'))
  await expect.poll(() => glass(0)).toContain('blur')
  expect(await glass(1)).toBe('none')
  const steps = await page.evaluate(async () => {
    const cards = document.querySelector('.cards')!
    const seen = new Set<number>()
    const end = Promise.withResolvers<void>()
    cards.addEventListener('scroll', () => { seen.add(cards.scrollLeft); setTimeout(end.resolve, 400) })
    dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight' }))
    await end.promise
    return seen.size
  })
  expect(steps).toBe(1)
  await stands(page, 'Bus times')
})

/** Break: let the first card take presses at once. */
test('the second tap of two on the button presses nothing on the card', async ({ company, page }) => {
  await page.clock.install({ time: '2026-05-04T12:00:00Z' })
  await company.open()
  await expect(edge(page)).toHaveText('5')
  await page.clock.pauseAt('2026-05-04T12:01:00Z')
  await edge(page).click()
  await expect(front(page).locator('.needs .advise')).toBeVisible()
  await expect(row(page).locator('.cards')).toHaveAttribute('inert')
  await page.clock.runFor(500)
  await expect(row(page).locator('.cards')).not.toHaveAttribute('inert')
})

/** Break: go on while a page of the card is open, or take a list that has no answer for an empty one. */
test('the card stays while he reads a page of it, and while nobody knows what waits', async ({ company, page }) => {
  await page.clock.install({ time: '2026-05-04T12:00:00Z' })
  await company.open()
  await edge(page).click()
  await expect(along(page)).toContainText('5 wait for you')
  const { ['page.waits']: waits } = company.answers
  delete company.answers['page.waits']
  company.move('waits')
  await expect(front(page)).toContainText('What waits on you has no answer now.')
  await page.clock.runFor(5_000)
  await stands(page, 'Garden shop')
  company.answers['page.waits'] = waits
  company.move('waits')
  await front(page).getByRole('button', { name: 'Open Status' }).click({ position: { x: 20, y: 12 } })
  settle(company, 'Offer delivery on Sundays?', 'Merge the calendar')
  await expect(along(page)).toContainText('Done')
  await page.clock.runFor(5_000)
  await expect(front(page).getByRole('button', { name: 'Back' })).toBeVisible()
  await risen(page)
  await front(page).getByRole('button', { name: 'Back' }).click()
  await page.clock.runFor(1_600)
  await expect(title(page)).toHaveText('Bus times')
  await page.clock.runFor(1_000)
  await stands(page, 'Bus times')
})

/** Break: give the line below more room, or let the button lie over the end of a view. */
test('the row shows all answers of a question at once, and its button covers nothing', async ({ company, page, isMobile }, info) => {
  company.answers['page.waits']!.items.splice(1, 1)
  for (const [width, height] of isMobile ? [[390, 664], [393, 659]] : [[1280, 800], [1440, 900], [1512, 860]]) {
    await page.setViewportSize({ width, height })
    await company.open()
    await edge(page).click()
    await expect(front(page).locator('.needs .says .button')).toHaveCount(4)
    const over = () => front(page).locator('.needs > .body').evaluate((one) => one.scrollHeight - one.clientHeight)
    await page.screenshot({ path: info.outputPath(`card-${width}-${height}.png`) })
    expect(await over()).toBeLessThanOrEqual(1)
    await page.keyboard.press('Escape')
    await expect(row(page)).toBeHidden()
    if (!isMobile) continue
    const low = async () => (await edge(page).boundingBox())!.y
    const end = async (name: string) => {
      await page.evaluate(() => scrollTo(0, document.body.scrollHeight))
      const box = (await page.locator(name).last().boundingBox())!
      return box.y + box.height
    }
    const corner = (await page.locator('.map-corner').boundingBox())!
    expect(corner.x).toBeGreaterThanOrEqual(0)
    expect(corner.x + corner.width).toBeLessThanOrEqual((await edge(page).boundingBox())!.x)
    await page.screenshot({ path: info.outputPath(`map-${width}-${height}.png`) })
    await company.see('Versions')
    await expect(page.locator('#versions table').first()).toBeVisible()
    expect(await end('#versions table')).toBeLessThanOrEqual(await low())
  }
})
