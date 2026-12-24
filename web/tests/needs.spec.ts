import type { Page } from '@playwright/test'
import { expect, test, type Company } from './open.js'

const edge = (page: Page) => page.locator('#needs')
const card = (page: Page) => page.locator('#card')
const bar = (page: Page) => page.getByRole('navigation', { name: 'What waits for you' })
const next = (page: Page) => bar(page).getByRole('button', { name: 'The next one' })

/** Takes what the list holds of these off it, as the company does once it is settled. */
function settle(company: Company, ...whats: string[]) {
  const waits = company.answers['page.waits']!
  waits.items = waits.items.filter(({ what }) => !whats.includes(what))
  waits.blockers = waits.blockers.filter(({ what }) => !whats.includes(what))
  company.move('waits')
}

/** Break: leave the card of an answered task where it is, or say "nothing" while a thing without a task waits. */
test('an answer on the card brings the next one, until nothing waits', async ({ company, page, isMobile }, info) => {
  if (isMobile) await page.setViewportSize({ width: 390, height: 844 })
  company.press = (sent) => {
    if (sent.send === 'ask') return { ask: { sentence: 'Item 1: yes', mark: 'c4' } }
    if (sent.send === 'word') return { said: { id: 'W-0001', sentence: 'Item 1: yes', undoable: false } }
  }
  const waits = company.answers['page.waits']!
  waits.hidden = 0
  waits.items = waits.items.filter(({ n }) => n !== 2)
  await company.open()
  await expect(edge(page)).toHaveText('3')
  await expect(page.locator('#count')).toContainText('3things wait on you')
  await page.screenshot({ path: info.outputPath('edge.png') })
  await edge(page).click()
  await expect(card(page).getByRole('heading', { name: 'Garden shop' })).toBeVisible()
  await expect(bar(page)).toContainText('Task 1 of 2')
  await page.screenshot({ path: info.outputPath('card.png') })
  await card(page).locator('.needs .advise').click()
  await expect(card(page).locator('.needs')).toContainText('You answered: yes')
  await expect(bar(page)).toContainText('Done')
  await expect(card(page).getByRole('heading', { name: 'Bus times' })).toBeVisible()
  await expect(bar(page)).toContainText('Task 1 of 1')
  settle(company, 'Offer delivery on Sundays?', 'Which town comes second?')
  await expect(card(page).getByRole('heading', { name: 'Without a task' })).toBeVisible()
  await expect(card(page).locator('.ask')).toHaveText([/Order new paper/])
  await expect(edge(page)).toHaveText('1')
  await page.waitForTimeout(600)
  await page.screenshot({ path: info.outputPath('rest.png') })
  settle(company, 'Order new paper')
  await expect(page.getByText('Nothing waits for you.')).toBeVisible()
  await expect(card(page)).toBeHidden()
  await expect(edge(page)).toBeHidden()
  await expect(page.locator('#count')).toBeEmpty()
  await expect(page.locator('.map-sun')).toHaveText('nothing waits on you')
  await page.screenshot({ path: info.outputPath('nothing.png') })
  await expect(page.getByText('Nothing waits for you.')).toBeHidden()
})

/** Break: leave out the last stop, keep the bar for a card that was opened on the map, or let the arrow back have the focus first. */
test('the keys lead to the next and back, and close', async ({ company, page }) => {
  await company.open()
  await expect(edge(page)).toHaveText('5')
  await edge(page).focus()
  await page.keyboard.press('Enter')
  await expect(bar(page)).toContainText('Task 1 of 2')
  await expect(card(page).getByRole('heading', { name: 'Garden shop' })).toBeFocused()
  await next(page).focus()
  await page.keyboard.press('Enter')
  await expect(bar(page)).toContainText('Task 2 of 2')
  await expect(card(page).getByRole('heading', { name: 'Bus times' })).toBeVisible()
  await expect(next(page)).toBeFocused()
  await page.keyboard.press('Enter')
  await expect(bar(page)).toContainText('Without a task')
  await expect(card(page)).toContainText('1 more waits whose words are not shown here.')
  await bar(page).getByRole('button', { name: 'The one before' }).click()
  await expect(bar(page)).toContainText('Task 2 of 2')
  await page.keyboard.press('Escape')
  await expect(card(page)).toBeHidden()
  await page.goto('http://page.test/#task/T-0001')
  await expect(card(page).getByRole('heading', { name: 'Garden shop' })).toBeVisible()
  await expect(bar(page)).toBeHidden()
})

/** Break: let the first card take presses at once. */
test('the second tap of two on the button presses nothing on the card', async ({ company, page }) => {
  await page.clock.install({ time: '2026-05-04T12:00:00Z' })
  await company.open()
  await expect(edge(page)).toHaveText('5')
  await page.clock.pauseAt('2026-05-04T12:01:00Z')
  await edge(page).click()
  await expect(card(page).locator('.needs .advise')).toBeVisible()
  await expect(card(page).locator('.stage')).toHaveAttribute('inert')
  await page.clock.runFor(500)
  await expect(card(page).locator('.stage')).not.toHaveAttribute('inert')
})

/** Break: go on while a page of the card is open, or take a list that has no answer for an empty one. */
test('the card stays while he reads a page of it, and while nobody knows what waits', async ({ company, page }) => {
  await page.clock.install({ time: '2026-05-04T12:00:00Z' })
  await company.open()
  await edge(page).click()
  await expect(bar(page)).toContainText('Task 1 of 2')
  const { ['page.waits']: waits } = company.answers
  delete company.answers['page.waits']
  company.move('waits')
  await expect(card(page)).toContainText('What waits on you has no answer now.')
  await page.clock.runFor(5_000)
  await expect(card(page).getByRole('heading', { name: 'Garden shop' })).toBeVisible()
  company.answers['page.waits'] = waits
  company.move('waits')
  await card(page).getByRole('button', { name: 'Open Status' }).click({ position: { x: 20, y: 12 } })
  settle(company, 'Offer delivery on Sundays?', 'Merge the calendar')
  await expect(bar(page)).toContainText('Done')
  await page.clock.runFor(5_000)
  await expect(card(page).getByRole('button', { name: 'Back' })).toBeVisible()
  await card(page).getByRole('button', { name: 'Back' }).click()
  await page.clock.runFor(1_600)
  await expect(card(page).getByRole('heading', { name: 'Bus times' })).toBeVisible()
})

/** Break: take the bar's room from the card, or let the button lie over the end of a view. */
test('the walk shows all answers of a question at once, and its button covers nothing', async ({ company, page, isMobile }, info) => {
  company.answers['page.waits']!.items.splice(1, 1)
  for (const [width, height] of isMobile ? [[390, 664], [393, 659]] : [[1280, 800], [1440, 900], [1512, 860]]) {
    await page.setViewportSize({ width, height })
    await company.open()
    await edge(page).click()
    await expect(card(page).locator('.needs .says .button')).toHaveCount(4)
    const over = () => card(page).locator('.needs > .body').evaluate((one) => one.scrollHeight - one.clientHeight)
    await page.screenshot({ path: info.outputPath(`card-${width}-${height}.png`) })
    expect(await over()).toBeLessThanOrEqual(1)
    await page.keyboard.press('Escape')
    await expect(card(page)).toBeHidden()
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
    await page.getByRole('link', { name: 'Versions' }).click()
    await expect(page.locator('#versions table').first()).toBeVisible()
    expect(await end('#versions table')).toBeLessThanOrEqual(await low())
  }
})
