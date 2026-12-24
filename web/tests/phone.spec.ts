import type { Locator, Page } from '@playwright/test'
import { type Company, expect, test } from './open.js'

const dialog = (page: Page) => page.locator('dialog.say')
/** An iPhone's window, and what its keyboard leaves of it. */
const PHONE = { width: 393, height: 659 }
const TYPING = { width: 393, height: 340 }

/** Each button is what a finger meets at its four corners and its middle: nothing cuts or covers it. */
async function whole(buttons: Locator, high = Infinity) {
  for (const button of await buttons.all()) {
    const hidden = await button.evaluate((one, high) => {
      const { left, right, top, bottom, width, height } = one.getBoundingClientRect()
      const round = 0.3 * Math.min(width, height)
      const points = [[left + round, top + round], [right - round, top + round], [left + round, bottom - round], [right - round, bottom - round], [left + width / 2, top + height / 2]]
      return points.filter(([x, y]) => y! > high || !one.contains(document.elementFromPoint(x!, y!))).length
    }, high)
    expect(hidden, `${await button.textContent()} is hidden`).toBe(0)
  }
}

async function writing(company: Company, page: Page) {
  await page.setViewportSize(PHONE)
  await company.open('/#waits/1')
  await page.locator('#waits details[open]').getByRole('button', { name: /answer/i }).last().click()
  await dialog(page).getByRole('textbox').fill('yes, from July')
}

// Breaks: keep the buttons in one row, or let them scroll away with the text.
test('every button of an answer can be pressed on a phone, with its keyboard too', async ({ company, page }, info) => {
  await writing(company, page)
  const buttons = dialog(page).getByRole('button')
  await expect(buttons.last()).toHaveText('Send')
  for (const window of [PHONE, TYPING]) {
    await page.setViewportSize(window)
    await whole(buttons)
    await page.screenshot({ path: info.outputPath(`answer-${window.height}.png`) })
  }
  // Wider letters take a second row.
  await page.evaluate(() => {
    const wider = new CSSStyleSheet()
    wider.replaceSync('body, button { letter-spacing: 0.12em !important }')
    document.adoptedStyleSheets = [wider]
  })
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

// Breaks: let the note scroll as a whole, or open who switches.
test('a move can be undone on a phone without a scroll', async ({ company, page }, info) => {
  company.press = (sent) => {
    if (sent.send === 'ask') return { ask: { sentence: 'Garden shop to Next', mark: 'c4' } }
    if (sent.send === 'word') return { said: { id: 'W-0001', sentence: 'Garden shop to Next', undoable: true } }
  }
  await page.setViewportSize(PHONE)
  await company.open('/#priorities')
  const choice = page.getByRole('combobox', { name: 'Orbit of Garden shop' })
  expect((await choice.boundingBox())!.height).toBeGreaterThanOrEqual(44)
  await choice.selectOption('Next')
  const note = page.locator('#priorities aside')
  await expect(note).toContainText('Moved.')
  await expect(note.getByRole('listitem')).toBeHidden()
  for (const window of [PHONE, TYPING]) {
    await page.setViewportSize(window)
    await whole(note.getByRole('button', { name: 'Undo' }))
    await page.screenshot({ path: info.outputPath(`move-${window.height}.png`) })
  }
  await note.getByText('Who switches: 1').click()
  await expect(note.getByRole('listitem')).toHaveText(['rev-1 to Bus times'])
  await whole(note.getByRole('button', { name: 'Undo' }))
})

// Break: let the number stand over the lists.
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
  await number.click()
  await expect(page.getByRole('dialog')).toBeVisible()
})
