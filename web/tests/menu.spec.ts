import type { Page } from '@playwright/test'
import { expect, test } from './open.js'

const tabs = (page: Page) => page.getByRole('navigation', { name: 'Views' }).getByRole('link')
const more = (page: Page) => page.getByRole('button', { name: 'More', exact: true })
const panel = (page: Page) => page.locator('#under')
const press = (page: Page, name: string) => panel(page).getByRole('button', { name, exact: true }).click()

const FIRST = ['Tasks', 'Waits on you', 'Missed', 'Priorities', 'Merges', 'Test runs', 'Interactions', 'Wishes']

// Breaks: keep no choice, or not its order; let a change wait for "Done"; or run over the window's edge.
test('the owner chooses the views in the menu and their order, and gets the first ones back', async ({ company, page }, info) => {
  await company.open()
  await expect(tabs(page)).toHaveText(FIRST)
  const row = await page.locator('.switch').evaluate((it) => [it.scrollWidth, it.clientWidth] as const)
  if (info.project.name !== 'android') expect(row[0]).toBeLessThanOrEqual(row[1])
  await more(page).click()
  await expect(panel(page).getByRole('listitem')).toHaveText(['Versions', 'What we know', 'Roles', 'Disk'])
  await press(page, 'Change the menu')
  await expect(panel(page).getByRole('button', { name: 'Put it back' })).toHaveCount(0)
  await press(page, 'Take Priorities out')
  await press(page, 'Add Disk')
  await press(page, 'Move Disk up')
  await expect(panel(page).getByRole('button', { name: 'Move Disk up' })).toBeFocused()
  await expect(panel(page).getByRole('button', { name: 'Done' })).toBeInViewport({ ratio: 1 })
  await page.screenshot({ path: info.outputPath('menu.png') })
  await page.keyboard.press('Escape')
  await expect(panel(page)).toBeHidden()
  const mine = ['Tasks', 'Waits on you', 'Missed', 'Merges', 'Test runs', 'Interactions', 'Disk', 'Wishes']
  await expect(tabs(page)).toHaveText(mine)
  await page.reload()
  await expect(tabs(page)).toHaveText(mine)
  await more(page).click()
  await press(page, 'Change the menu')
  await press(page, 'Put it back as it was')
  await expect(tabs(page)).toHaveText(FIRST)
  await page.mouse.click(5, page.viewportSize()!.height - 5)
  await expect(panel(page)).toBeHidden()
  await page.reload()
  await expect(tabs(page)).toHaveText(FIRST)
})

// Break: scroll to the tab of the open view before it is shown.
test('a view opened from "More" has its tab in sight', async ({ company, page }) => {
  await company.open()
  await more(page).click()
  await panel(page).getByRole('link', { name: 'Disk' }).click()
  await expect(tabs(page).filter({ hasText: 'Disk' })).toBeInViewport({ ratio: 1 })
})

// Break: show no tab, or no line under "More", for a view that the kept choice does not name.
test('a view that a later version brings stands under "More", and one that is gone nowhere', async ({ company, page }) => {
  await page.addInitScript(() => localStorage.setItem('menu', '["runs","gone","shape"]'))
  await company.open()
  await expect(tabs(page)).toHaveText(['Test runs', 'Tasks'])
  await more(page).click()
  const others = ['Waits on you', 'Missed', 'Priorities', 'Merges', 'Interactions', 'Wishes', 'Versions', 'What we know', 'Roles', 'Disk']
  await expect(panel(page).getByRole('listitem')).toHaveText(others)
})

// Breaks: open nothing for a view that is not in the menu, keep its tab once it is left, or hide the number with its view.
test('what is not in the menu opens by its link, and the number of what waits stays', async ({ company, page }) => {
  await page.addInitScript(() => localStorage.setItem('menu', '["shape","runs"]'))
  await company.open('/#disk')
  await expect(page.getByRole('region', { name: 'Disk' })).toBeVisible()
  await expect(tabs(page)).toHaveText(['Tasks', 'Test runs', 'Disk'])
  await expect(page.locator('#count b').filter({ hasText: /^5$/, visible: true })).toHaveCount(1)
  await more(page).click()
  await panel(page).getByRole('link', { name: 'Waits on you' }).click()
  await expect(panel(page)).toBeHidden()
  await expect(page.getByRole('region', { name: 'Waits on you' })).toBeVisible()
  await expect(tabs(page)).toHaveText(['Tasks', 'Test runs', 'Waits on you'])
})

// Break: take a kept text for a choice that is none.
test('a kept text that is no choice changes nothing', async ({ company, page }) => {
  await page.addInitScript(() => localStorage.setItem('menu', '{"shape":1}'))
  await company.open()
  await expect(tabs(page)).toHaveText(FIRST)
})
