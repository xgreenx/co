import { COLOURS, kind } from '../planets.js'
import { expect, test } from './open.js'

/** What the card's ground is painted in, as the browser says it. */
const BASE = 'rgb(3, 20, 12)'

// Break: pick the kind by the last digit of the id, or by the length of the list of tasks.
test('a task keeps the kind of its planet, and the tasks spread over all six', () => {
  const ids = Array.from({ length: 300 }, (_, i) => `T-${`${i + 1}`.padStart(4, '0')}`)
  // Pinned: another kind would give a task another planet.
  expect(ids.slice(0, 7).map(kind)).toEqual(['swirl', 'ice', 'violet', 'cracked', 'ocean', 'violet', 'gas'])
  for (const one of Object.keys(COLOURS)) expect(ids.filter((id) => kind(id) === one).length).toBeGreaterThan(30)
})

// Breaks: leave the colours of the first task to the next one; or show a card without its picture as empty.
test('the card has the colours of its planet and the planet behind it', async ({ company, page }, info) => {
  await company.open('/#task/T-0001')
  const deck = page.locator('#card .deck')
  await expect(deck).toHaveCSS('background-color', BASE)
  await expect(deck.locator('.planet')).toHaveClass(/there/)
  await expect(deck.locator('.planet')).toHaveJSProperty('width', 640)
  await page.screenshot({ path: info.outputPath('planet.png') })
  await page.evaluate(() => { location.hash = '#task/T-0002' })
  await expect(deck).toHaveCSS('background-color', 'rgb(6, 20, 26)')
})

test('a card whose picture does not load has its colours', async ({ company, page }) => {
  await company.open('/')
  await page.route('**/planets/*.webp', (route) => route.fulfill({ status: 503 }))
  await page.evaluate(() => { location.hash = '#task/T-0001' })
  await expect(page.locator('#card .deck')).toHaveCSS('background-color', BASE)
  await expect(page.locator('#card .planet')).not.toHaveClass(/there/)
  await expect(page.locator('#card .status .now')).toBeVisible()
})

// Breaks: keep the choice for this card alone; or let Escape close the card while the slider is open.
test('the glass goes from clear to solid, and stays so after a reload', async ({ company, page }, info) => {
  await company.open('/#task/T-0001')
  const open = page.getByRole('button', { name: 'Glass' })
  const slider = page.getByRole('slider', { name: 'How solid the glass is' })
  await expect(slider).toBeHidden()
  await open.click()
  await expect(slider).toBeFocused()
  await expect(slider).toHaveValue('20')
  await page.screenshot({ path: info.outputPath('slider.png') })
  await slider.fill('90')
  await page.keyboard.press('Escape')
  await expect(slider).toBeHidden()
  await expect(page.locator('#card')).toBeVisible()
  await page.reload()
  await open.click()
  await expect(slider).toHaveValue('90')
  await expect(page.locator('html')).toHaveCSS('--firm', '0.9')
  await page.locator('#card h2').click()
  await expect(slider).toBeHidden()
})
