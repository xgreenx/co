import type { Page } from '@playwright/test'
import { expect, test } from './open.js'

const planet = (page: Page, id: string) => page.locator(`.map-planet[data-task="${id}"]`)

/** Whether the buttons of the map lie on a part of it. */
const covered = (page: Page, id: string) =>
  planet(page, id).evaluate((button) => {
    const one = button.getBoundingClientRect()
    const corner = document.querySelector('.map-corner')!.getBoundingClientRect()
    return one.right > corner.left && one.left < corner.right && one.bottom > corner.top && one.top < corner.bottom
  })

/** Whether the middle of it is seen and nothing lies on it. */
const free = (page: Page, id: string) =>
  planet(page, id).evaluate((button) => {
    const { x, y, width, height } = button.getBoundingClientRect()
    return button.contains(document.elementFromPoint(x + width / 2, y + height / 2))
  })

const middle = async (page: Page, id: string) => {
  const box = (await planet(page, id).boundingBox())!
  return { x: box.x + box.width / 2, y: box.y + box.height / 2 }
}

/** Expects the whole planet within the sky. */
async function inside(page: Page, id: string) {
  const sky = (await page.locator('.map-sky').boundingBox())!
  const { x, y, width, height } = (await planet(page, id).boundingBox())!
  expect(x).toBeGreaterThan(sky.x)
  expect(y).toBeGreaterThan(sky.y)
  expect(x + width).toBeLessThan(sky.x + sky.width)
  expect(y + height).toBeLessThan(sky.y + sky.height)
}

/** The map hears of its new size before the next picture. */
const drawn = (page: Page) =>
  page.evaluate(() => new Promise((drawn) => requestAnimationFrame(() => requestAnimationFrame(drawn))))

test('the first view shows what is on now, and the sun counts what waits', async ({ company, page }, info) => {
  await company.open()
  await expect(page.locator('#read')).toContainText('Read at')
  await expect(planet(page, 'T-0001')).toBeVisible()
  await drawn(page)
  for (const id of ['T-0001', 'T-0002']) {
    expect(await free(page, id)).toBe(true)
    const height = () => planet(page, id).locator('b').evaluate((percent) => percent.getBoundingClientRect().height)
    await expect.poll(height).toBeGreaterThan(20)
    expect(await covered(page, id)).toBe(false)
  }
  await expect(page.locator('.map-sun')).toHaveText('5wait on you')
  await expect(page.locator('.map-name:visible').first()).toHaveText('Now · 2')
  const wider = await page.evaluate(() => document.documentElement.scrollWidth > innerWidth)
  expect(wider).toBe(false)
  await page.screenshot({ path: info.outputPath('map.png') })
  await page.getByRole('button', { name: 'Whole map' }).click()
  await expect(page.locator('.map-edge:visible')).toHaveCount(0)
  for (const id of ['T-0003', 'T-0004', 'T-0005']) await expect(planet(page, id)).toBeInViewport()
  await page.screenshot({ path: info.outputPath('whole.png') })
})

for (const late of ['page.tasks', 'page.waits'] as const)
  test(`the first view on a phone is the same when ${late} answers last`, async ({ company, page }) => {
    await page.setViewportSize({ width: 412, height: 839 })
    const answer = Promise.withResolvers<void>()
    company.held[late] = answer.promise
    await company.open()
    const first = late === 'page.tasks' ? page.locator('.map-sun') : planet(page, 'T-0001')
    await expect(first).toContainText(late === 'page.tasks' ? 'wait on you' : '%')
    await drawn(page)
    answer.resolve()
    await expect(page.locator('#read')).toContainText('Read at')
    await drawn(page)
    for (const id of ['T-0001', 'T-0002']) {
      await inside(page, id)
      expect((await planet(page, id).locator('b').boundingBox())!.height).toBeGreaterThan(20)
    }
  })

// Break: let the name of the orbit stand over its planets at every zoom.
test('the orbit of now has its name on a phone, and gives way to the names of its tasks when it is full', async ({ company, page }) => {
  await page.setViewportSize({ width: 393, height: 659 })
  await company.open()
  const name = page.locator('.map-name', { hasText: 'Now' })
  await expect(name).toHaveText('Now · 2')
  await expect(name).toBeInViewport({ ratio: 1 })
  const { tasks } = company.answers['page.tasks']!
  const one = tasks.find((task) => task.id === 'T-0001')!
  for (let i = 10; i < 18; i++) tasks.push({ ...one, id: `T-00${i}` })
  company.move('prs')
  await expect(name).toHaveText('Now · 10')
  await expect(name).toBeHidden()
  expect(await page.locator('.map-label:not(.map-unseen):visible').count()).toBeGreaterThan(3)
  // Close by, where a planet holds its own name, the orbit has its name again, over its planets.
  await page.setViewportSize({ width: 1280, height: 800 })
  while (await page.locator('.map-small').count()) await page.getByRole('button', { name: 'Larger' }).click()
  await expect(name).toBeInViewport({ ratio: 1 })
  const onTop = await name.evaluate((words) => {
    words.style.pointerEvents = 'auto'
    const { left, right, top, bottom } = words.getBoundingClientRect()
    const middle = (top + bottom) / 2
    return [left + 12, (left + right) / 2, right - 12].every((x) => document.elementFromPoint(x, middle) === words)
  })
  expect(onTop).toBe(true)
})

test('the tasks come into view after a drag of the empty sky', async ({ company, page }) => {
  await page.setViewportSize({ width: 412, height: 839 })
  const answer = Promise.withResolvers<void>()
  company.held['page.tasks'] = answer.promise
  await company.open()
  await expect(page.locator('.map-sun')).toContainText('wait on you')
  await drawn(page)
  const before = (await page.locator('.map-sun').boundingBox())!
  const sky = (await page.locator('.map-sky').boundingBox())!
  await page.mouse.move(sky.x + 30, sky.y + 30)
  await page.mouse.down()
  await page.mouse.move(sky.x + 230, sky.y + 130, { steps: 4 })
  await page.mouse.up()
  await expect.poll(async () => (await page.locator('.map-sun').boundingBox())!.x).toBeGreaterThan(before.x + 50)
  answer.resolve()
  await expect(page.locator('#read')).toContainText('Read at')
  await drawn(page)
  for (const id of ['T-0001', 'T-0002']) await inside(page, id)
})

test('the map grows by a press before the tasks are read', async ({ company, page }) => {
  await page.setViewportSize({ width: 412, height: 839 })
  const answer = Promise.withResolvers<void>()
  company.held['page.tasks'] = answer.promise
  await company.open()
  await expect(page.locator('.map > .none')).toHaveText('Reading the tasks…')
  await expect(page.locator('.map-sun')).toContainText('wait on you')
  await drawn(page)
  const size = async () => (await page.locator('.map-sun').boundingBox())!.width
  const before = await size()
  await page.getByRole('button', { name: 'Larger' }).click()
  await expect.poll(size).toBeGreaterThan(before)
  answer.resolve()
})

test('a view that somebody chose stays when the head of the page grows', async ({ company, page }) => {
  await page.setViewportSize({ width: 412, height: 839 })
  await company.open()
  await expect(page.locator('#read')).toContainText('Read at')
  await page.getByRole('button', { name: 'Larger' }).click()
  await drawn(page)
  const size = async () => (await planet(page, 'T-0001').boundingBox())!.width
  const high = () => page.locator('.map-sky').evaluate((sky) => sky.clientHeight)
  const [before, sky] = [await size(), await high()]
  await page.locator('header').evaluate((head) => { head.style.minHeight = `${head.clientHeight + 200}px` })
  await expect.poll(high).toBeLessThan(sky)
  await drawn(page)
  expect(await size()).toBeCloseTo(before)
})

test('a drag moves the map and presses nothing', async ({ company, page }) => {
  await company.open()
  await expect(page.locator('#read')).toContainText('Read at')
  const from = await middle(page, 'T-0001')
  await page.mouse.move(from.x, from.y)
  await page.mouse.down()
  await page.mouse.move(from.x + 30, from.y - 20)
  await page.mouse.move(from.x + 60, from.y - 40)
  // A hand that rests before it lets go leaves the map where it is.
  await page.waitForTimeout(100)
  await page.mouse.up()
  const to = await middle(page, 'T-0001')
  expect(Math.round(to.x - from.x)).toBe(60)
  expect(Math.round(to.y - from.y)).toBe(-40)
  await expect(page.getByRole('dialog')).toBeHidden()
  await page.mouse.click(to.x, to.y)
  await expect(page.getByRole('dialog', { name: 'Garden shop' })).toBeVisible()
})

test('an arrow at the edge leads to what lies outside', async ({ company, page }) => {
  await company.open()
  await expect(page.locator('#read')).toContainText('Read at')
  for (let i = 0; i < 6; i++) await page.getByRole('button', { name: 'Larger' }).click()
  const arrow = page.locator('.map-edge.map-asks').first()
  await expect(arrow).toContainText('on you')
  await arrow.click()
  await expect.poll(async () => (await free(page, 'T-0001')) || (await free(page, 'T-0002'))).toBe(true)
})

test('the keyboard walks over the map and opens a planet that was outside', async ({ company, page }) => {
  await company.open()
  await expect(page.locator('#read')).toContainText('Read at')
  await planet(page, 'T-0002').focus()
  for (const id of ['T-0003', 'T-0004', 'T-0005']) {
    await page.keyboard.press('Tab')
    await expect(planet(page, id)).toBeFocused()
    await expect.poll(() => free(page, id)).toBe(true)
  }
  await page.keyboard.press('Enter')
  await expect(page.getByRole('dialog', { name: 'Choir plan' })).toBeVisible()
})

test('a new answer leaves the view and the planets where they are', async ({ company, page }) => {
  await company.open()
  await expect(page.locator('#read')).toContainText('Read at')
  await page.getByRole('button', { name: 'Larger' }).click()
  await page.waitForTimeout(100)
  const before = await middle(page, 'T-0001')
  company.answers['page.tasks']!.tasks[0].filled = { done: 19, all: 25 }
  company.move('prs')
  await expect(planet(page, 'T-0001').locator('b')).toHaveText('76%')
  expect(await middle(page, 'T-0001')).toEqual(before)
  await page.goto('http://page.test/#versions')
  await expect(page.locator('#shape')).toBeHidden()
  await page.goto('http://page.test/#')
  expect(await middle(page, 'T-0001')).toEqual(before)
})

test('the planets keep their places when the head of the page grows', async ({ company, page }) => {
  // The sky is higher than wide until the head grows.
  await page.setViewportSize({ width: 412, height: 1000 })
  await company.open()
  await expect(page.locator('#read')).toContainText('Read at')
  const place = () => planet(page, 'T-0003').getAttribute('style')
  const before = await place()
  const high = () => page.locator('.map-sky').evaluate((sky) => sky.clientHeight)
  const sky = await high()
  await page.locator('header').evaluate((head) => { head.style.minHeight = `${head.clientHeight + 200}px` })
  await expect.poll(high).toBeLessThan(sky)
  await drawn(page)
  expect(await place()).toBe(before)
})

test('a task that comes to another orbit is reached there by the keyboard, and keeps the focus', async ({ company, page }) => {
  await company.open()
  await expect(page.locator('#read')).toContainText('Read at')
  await planet(page, 'T-0005').focus()
  const { tasks } = company.answers['page.tasks']!
  const choir = tasks.pop()!
  tasks.unshift({ ...choir, orbit: 'now' })
  company.move('prs')
  await expect(planet(page, 'T-0005')).toHaveAccessibleName(/on Now/)
  await expect(planet(page, 'T-0005')).toBeFocused()
  await page.keyboard.press('Tab')
  await expect(planet(page, 'T-0001')).toBeFocused()
})
