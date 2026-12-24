// What stands on the page stays there while its words do: a press that begins on a button must end on the same one.

import type { ElementHandle, Page } from '@playwright/test'
import { marks } from './answers.js'
import { type Company, expect, test } from './open.js'

// A minute that turns changes the words.
test.beforeEach(({ page }) => page.clock.setFixedTime('2026-05-04T12:00:00Z'))

/** Each view, with the route that it alone asks for. */
const VIEWS = {
  waits: undefined,
  priorities: undefined,
  ring: undefined,
  versions: 'versions.read',
  missed: undefined,
  notes: 'page.notes',
  roles: 'page.roles',
  wishes: 'page.wishes',
  disk: 'disk.look',
} as const

/** Waits until the page has drawn what it asked for, `route` too. */
async function read(page: Page, starts: () => Promise<unknown> | void, route = 'page.waits') {
  const came = page.waitForResponse((response) => new URL(response.url()).pathname === `/answers/${route}`)
  await starts()
  await (await came).finished()
  await expect(page.locator('#read')).toContainText('Read at')
  await page.evaluate(() => new Promise((drawn) => requestAnimationFrame(() => requestAnimationFrame(drawn))))
}

/** Has every part answer once more with what it said before. */
async function again(company: Company, page: Page, route?: string) {
  await page.locator('#read').evaluate((it) => { it.textContent = '' })
  // A move of `unnamed` clears the page: what stands may no longer be shown.
  const { started: _, unnamed: __, ...all } = marks
  await read(page, () => company.move(...(Object.keys(all) as (keyof typeof all)[])), route)
}

/** All in `place` that can be pressed or read, once there is any: a view's script may come after its answer. */
async function drawn(page: Page, place: string, which = ':is(button, a, summary, select, li, p)') {
  const all = page.locator(`${place} ${which}`)
  await expect(all).not.toHaveCount(0)
  return all.elementHandles()
}

/** The words of those that left the page. */
async function gone(all: ElementHandle<Node>[]) {
  const left = await Promise.all(all.map((one) => one.evaluate((it) => (it.isConnected ? null : it.textContent))))
  return left.filter((words) => words !== null)
}

// Break: compare the holder too in `swap`, or draw an equal answer of the disk anew.
for (const [view, route] of Object.entries(VIEWS)) test(`the same answer leaves all that stands in ${view}`, async ({ company, page }) => {
  await read(page, () => company.open(`/#${view}`), route)
  const all = await drawn(page, `#${view}`)
  await again(company, page, route)
  expect(await gone(all)).toEqual([])
})

test('the same answer leaves all that stands on a card', async ({ company, page }) => {
  await read(page, () => company.open('/#task/T-0001'))
  await expect(page.locator('#card .tile.needs').getByRole('button', { name: /^yes/ })).toBeVisible()
  const all = await drawn(page, '#card')
  await again(company, page)
  expect(await gone(all)).toEqual([])
})

test('a press during which the same answer comes counts', async ({ company, page }) => {
  await read(page, () => company.open('/#task/T-0001'))
  await page.locator('#card .tile.needs').getByRole('button', { name: /^yes/ }).hover()
  await page.mouse.down()
  await again(company, page)
  await page.mouse.up()
  await expect.poll(() => company.sent).toContainEqual(expect.objectContaining({ word: expect.objectContaining({ says: 'answer', text: 'yes' }) }))
})

// Break: draw the heading of the wishes with their lines.
test('a name that comes later leaves the buttons over the wishes', async ({ company, page }) => {
  const [task] = company.answers['page.tasks']!.tasks
  await read(page, () => company.open('/#wishes'), 'page.wishes')
  const all = await drawn(page, '#wishes', '.kinds button')
  task.title = 'Garden shop by the sea'
  await again(company, page, 'page.wishes')
  await expect(page.locator('#wishes')).toContainText('Garden shop by the sea')
  expect(await gone(all)).toEqual([])
})
