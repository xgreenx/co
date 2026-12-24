import type { Page } from '@playwright/test'
import { type Company, expect, tab, test } from './open.js'

/** 45 minutes after the first member took the piece on the calendar. */
const NOW = new Date('2026-05-04T10:20:00Z')
const LONG = 'Calendar: the days without delivery, with every holiday of each town the garden shop sells to'

// Breaks: take the first piece for the one written last; count the piece on hold; or say "At rest" of a member at work whose pieces are not shown.
test('a member in the list says which piece they hold, of several the latest, and since when they are at work', async ({ company, page }, info) => {
  await page.clock.setFixedTime(NOW)
  const [shop, bus, , maps] = company.answers['page.tasks']!.tasks
  const held = shop.rows[0]!
  const piece = (id: string, written: string | null, on_hold: string | null = null) => ({ ...held, id, label: id, taken: null, written, on_hold })
  shop.rows = [
    piece('Till', '2026-05-04T08:00:00Z'),
    { ...piece('Calendar', '2026-05-04T09:35:00Z'), label: LONG },
    piece('Stock', '2026-05-04T10:00:00Z', 'the spring'),
  ]
  bus.rows = [piece('Stops', null)]
  maps.rows = [{ ...held, owners: ['dev-2'] }]
  await company.open('/#ring')
  const ring = page.getByRole('region', { name: 'Interactions' })
  const does = ring.locator('.told .doing')
  await ring.getByRole('button', { name: 'dev-1' }).click()
  await expect(does).toContainText(LONG)
  await expect(does).toContainText('Latest: Calendar')
  await expect(does).toContainText('Garden shop, one of 3 pieces')
  await expect(does).toContainText('At work since')
  // A long title ends after its second line.
  const lines = await does.locator('b').evaluate((title) => title.clientHeight / parseFloat(getComputedStyle(title).lineHeight))
  expect(Math.round(lines)).toBeLessThanOrEqual(2)
  await page.screenshot({ path: info.outputPath('list.png') })
  await ring.getByRole('button', { name: 'dev-2' }).click()
  await expect(does).toHaveText(/^Calendar: days without deliveryOld maps for 45 minAt rest since/)
  await ring.getByRole('button', { name: 'rev-1' }).click()
  await expect(does).toContainText('On no piece shown here')
  // Without any moment nobody says which is the latest.
  for (const row of [...shop.rows, ...bus.rows]) row.written = null
  company.move('store')
  await ring.getByRole('button', { name: 'dev-1' }).click()
  await expect(does).toContainText('Holds 3 pieces')
})

/** The map of the sample, so big that the first view has the names on the planets. */
async function map(company: Company, page: Page) {
  await page.setViewportSize({ width: 1700, height: 1300 })
  await page.clock.setFixedTime(NOW)
  await company.open('/#map')
  const planet = page.locator('.map-planet[data-task="T-0001"]')
  await expect(planet).toBeVisible()
  return { planet, note: page.getByRole('tooltip') }
}

// Breaks: say what everybody on the planet does; or put the note beside the planet alone and not its sign.
test('on the map a name under the pointer says what that member does, clear of the red sign', async ({ company, page }, info) => {
  test.skip(info.project.name === 'android', 'a phone has no pointer: a tap opens the task')
  const { planet, note } = await map(company, page)
  await planet.getByText('dev-1', { exact: true }).hover()
  await expect(note).toHaveText(/^dev-1Calendar: days without deliveryGarden shop for 45 minAt work since [\d:]+$/)
  await page.screenshot({ path: info.outputPath('map.png') })
  const [words, sign] = [(await note.boundingBox())!, (await planet.locator('.sign').boundingBox())!]
  const beside = words.x + words.width <= sign.x || words.x >= sign.x + sign.width
  const over = words.y + words.height <= sign.y || words.y >= sign.y + sign.height
  expect(beside || over).toBe(true)
  await page.mouse.move(0, 0)
  await expect(note).toBeHidden()
})

// Breaks: show the note at the pointer alone; or hide it at Escape and leave the planet described by it.
test('on the map the keyboard hears what each member on a planet does, until Escape', async ({ company, page }, info) => {
  test.skip(info.project.name === 'android', 'a phone has no keyboard')
  const { planet, note } = await map(company, page)
  await page.locator('.map-sun').focus()
  await tab(page)
  await expect(planet).toBeFocused()
  await expect(planet).toHaveAccessibleDescription(/dev-1.*Calendar.*dev-2.*Basket/)
  await page.keyboard.press('Escape')
  await expect(note).toBeHidden()
  await expect(planet).toHaveAccessibleDescription('')
  await tab(page)
  await expect(page.locator('.map-planet[data-task="T-0002"]')).toHaveAccessibleDescription(/^rev-1 .*Holds 2 pieces/)
})

// Break: load the note as the map stands, or at any touch.
test('the note comes with the first mouse on the map, and never on a phone', async ({ company, page }, info) => {
  const asked: string[] = []
  page.on('request', (request) => asked.push(new URL(request.url()).pathname))
  const { planet, note } = await map(company, page)
  expect(asked).toContain('/map/map.js')
  expect(asked).not.toContain('/map/note.js')
  if (info.project.name === 'android') {
    await planet.tap()
    await expect(page.getByRole('dialog')).toBeVisible()
    expect(asked).not.toContain('/map/note.js')
    return
  }
  await planet.getByText('dev-1', { exact: true }).hover()
  await expect(note).toBeVisible()
  expect(asked).toContain('/map/note.js')
})
