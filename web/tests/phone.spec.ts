import type { Locator, Page } from '@playwright/test'
import { type Company, expect, test } from './open.js'

const dialog = (page: Page) => page.locator('dialog.say')
/** An iPhone's window, and what its keyboard leaves of it. */
const PHONE = { width: 393, height: 659 }
const TYPING = { width: 393, height: 340 }

/** Each button is what a finger meets at its four corners and its middle: nothing cuts or covers it. */
async function whole(buttons: Locator, high = Infinity) {
  for (const button of await buttons.all()) {
    const hidden = () => button.evaluate((one, high) => {
      const { left, right, top, bottom, width, height } = one.getBoundingClientRect()
      const round = 0.3 * Math.min(width, height)
      const points = [[left + round, top + round], [right - round, top + round], [left + round, bottom - round], [right - round, bottom - round], [left + width / 2, top + height / 2]]
      return points.filter(([x, y]) => y! > high || !one.contains(document.elementFromPoint(x!, y!))).length
    }, high)
    // The page hears of another window a moment later.
    await expect.poll(hidden, { message: `${await button.textContent()} is hidden` }).toBe(0)
  }
}

async function writing(company: Company, page: Page) {
  await page.setViewportSize(PHONE)
  await company.open('/#waits/1')
  await page.locator('#waits details[open]').getByRole('button', { name: /answer/i }).last().click()
  await dialog(page).getByRole('textbox').fill('yes, from July')
}

// Break: let the buttons scroll away with the text.
test('every button of an answer can be pressed on a phone, with its keyboard too', async ({ company, page }, info) => {
  await writing(company, page)
  const buttons = dialog(page).getByRole('button')
  await expect(buttons.last()).toHaveText('Send')
  for (const window of [PHONE, TYPING]) {
    await page.setViewportSize(window)
    await dialog(page).evaluate((one) => one.scrollTo(0, 0))
    await whole(buttons)
    await page.screenshot({ path: info.outputPath(`answer-${window.height}.png`) })
  }
  // Wider letters take a second row, and on a lower window the text is longer than what a keyboard leaves.
  await page.setViewportSize({ width: 393, height: 260 })
  await page.evaluate(() => {
    const wider = new CSSStyleSheet()
    wider.replaceSync('body, button { letter-spacing: 0.12em !important }')
    document.adoptedStyleSheets = [wider]
  })
  await dialog(page).evaluate((one) => one.scrollTo(0, 0))
  expect(await dialog(page).evaluate((one) => one.scrollHeight - one.clientHeight)).toBeGreaterThan(0)
  await whole(buttons)
  expect(await dialog(page).getByRole('textbox').evaluate((one) => getComputedStyle(one).fontSize)).toBe('16px')
})

// Break: take the window's height for what one sees.
test('a keyboard that lies over the window leaves the buttons in sight', async ({ company, page }) => {
  await writing(company, page)
  await page.evaluate((height) => {
    Object.defineProperty(visualViewport, 'height', { get: () => height })
    visualViewport!.dispatchEvent(new Event('resize'))
  }, TYPING.height)
  await whole(dialog(page).getByRole('button'), TYPING.height)
})

// Breaks: let the note scroll as a whole, open who switches, or leave the note below the list before a move.
test('a move can be undone on a phone without a scroll', async ({ company, page }, info) => {
  company.press = (sent) => {
    if (sent.send === 'ask') return { ask: { sentence: 'Garden shop to Next', mark: 'c4' } }
    if (sent.send === 'word') return { said: { id: 'W-0001', sentence: 'Garden shop to Next', undoable: true } }
  }
  await page.setViewportSize(PHONE)
  await company.open('/#priorities')
  const choice = page.getByRole('combobox', { name: 'Orbit of Garden shop' })
  expect((await choice.boundingBox())!.height).toBeGreaterThanOrEqual(44)
  // Before the first move one line stands above the list.
  const note = page.locator('#priorities aside')
  const line = (await note.boundingBox())!
  expect(line.height).toBeLessThan(44)
  expect(line.y + line.height).toBeLessThanOrEqual((await page.locator('#priorities .orbits').boundingBox())!.y)
  await choice.selectOption('Next')
  await expect(note).toContainText('Moved.')
  await expect(note.getByRole('listitem')).toBeHidden()
  for (const window of [PHONE, TYPING]) {
    await page.setViewportSize(window)
    await whole(note.getByRole('button', { name: 'Undo' }))
    await page.screenshot({ path: info.outputPath(`move-${window.height}.png`) })
  }
  // The list ends above the note.
  await page.setViewportSize(PHONE)
  await page.evaluate(() => scrollTo(0, document.body.scrollHeight))
  await whole(page.getByRole('combobox').last())
  await note.getByText('Who switches: 1').click()
  await expect(note.getByRole('listitem')).toHaveText(['rev-1 to Bus times'])
  await whole(note.getByRole('button', { name: 'Undo' }))
})

// Breaks: let the number stand over the lists, or the head scroll away with one.
test('over a list on a phone the number of what waits stands in the head, and opens it', async ({ company, page }, info) => {
  await page.setViewportSize(PHONE)
  await company.open('/#priorities')
  const number = page.locator('#needs')
  await expect(number).toHaveText('5')
  await whole(number)
  const { x, y, width, height } = (await number.boundingBox())!
  const head = (await page.locator('header').boundingBox())!
  expect(y + height).toBeLessThanOrEqual(head.y + head.height)
  expect(x + width).toBeLessThanOrEqual((await page.locator('#more').boundingBox())!.x)
  await expect(page.getByText('5', { exact: true }).filter({ visible: true })).toHaveCount(2)
  await page.screenshot({ path: info.outputPath('number.png') })
  await page.setViewportSize(TYPING)
  await page.evaluate(() => scrollTo(0, document.body.scrollHeight))
  expect(await page.evaluate(() => scrollY)).toBeGreaterThan(100)
  await whole(number)
  await page.screenshot({ path: info.outputPath('scrolled.png') })
  await number.click()
  await expect(page.getByRole('dialog')).toBeVisible()
})

/** What is opened stands whole below the head, which keeps its place while the page scrolls. */
async function below(page: Page, item: Locator) {
  await expect.poll(() => page.evaluate(() => scrollY)).toBeGreaterThan(0)
  const head = (await page.locator('header').boundingBox())!
  expect((await item.boundingBox())!.y).toBeGreaterThanOrEqual(head.y + head.height)
}

// Breaks: leave out the room that the head takes from what is scrolled to; scroll there only as the view loads.
for (const slow of [false, true]) {
  test(`an item that is opened by its link stands below the head on a phone${slow ? ', also where the answer comes after the view' : ''}`, async ({ company, page }) => {
    const answer = Promise.withResolvers<void>()
    if (slow) company.held['page.waits'] = answer.promise
    await page.setViewportSize(TYPING)
    await company.open('/#waits/3')
    if (slow) await expect(page.locator('#waits')).toContainText('Reading what waits on you')
    answer.resolve()
    const item = page.locator('#waits details[open]')
    await expect(item).toBeVisible()
    await below(page, item)
  })
}

// Breaks: leave the words in the menu's row; leave out the room for their own.
test('a role stands below the head on a phone while the count has no answer', async ({ company, page }) => {
  delete company.answers['page.waits']
  // Lower than the role, whose begin is then what the page scrolls to.
  await page.setViewportSize({ width: 393, height: 240 })
  await company.open('/#roles')
  await expect(page.locator('#count')).toHaveText('What waits on you has no answer now')
  await page.getByRole('navigation', { name: 'Roles' }).getByRole('link').last().click()
  await expect(page).toHaveURL(/#roles\/.+/)
  expect((await page.locator('header .switch').boundingBox())!.width).toBeGreaterThan(200)
  const role = page.locator('#roles article')
  expect((await role.boundingBox())!.height).toBeGreaterThan(240)
  await below(page, role)
})
