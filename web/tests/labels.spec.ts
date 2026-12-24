import type { Page } from '@playwright/test'
import { type Company, expect, test } from './open.js'

const LONG = 'Phone testing of the summer market stalls on this street: every size of screen, in sun and in rain'
const TITLES = ['Garden shop', LONG, 'Autumn letter to all members', 'The bakery opens its second oven', 'Trains', 'A calendar for the whole village', 'Water for the upper fields', 'Library cards', 'Repair of the long bridge', 'Five new boats', 'Lasting permits for the market', 'School kitchen', 'Night bus', 'Old mill']

/** Fourteen tasks, seven of them on now, the second one with a title that no planet holds, the sixth without a plan. */
function many(company: Company) {
  const answer = company.answers['page.tasks']!
  const [one] = answer.tasks
  answer.tasks = TITLES.map((title, i) => ({
    ...one!, id: `T-00${10 + i}`, title, orbit: i < 7 ? ('now' as const) : i < 10 ? ('next' as const) : ('later' as const), filled: i === 5 ? null : { all: 9, done: i % 9 },
  }))
}
const names = (page: Page) => page.locator('.map-label:not(.map-unseen):visible')

/** Which names, red signs, planets and names of orbits lie on a name, and which name leaves the sky. */
const faults = (page: Page) =>
  page.evaluate(() => {
    const box = (one: Element) => one.getBoundingClientRect()
    const sky = box(document.querySelector('.map-sky')!)
    const seen = (all: string) => [...document.querySelectorAll(all)].filter((one) => box(one).width)
    const labels = seen('.map-label:not(.map-unseen)')
    const meet = (a: DOMRect, b: DOMRect) => a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
    const round = (a: DOMRect, b: DOMRect) => {
      const [x, y] = [b.left + b.width / 2, b.top + b.height / 2]
      return Math.hypot(Math.max(a.left, Math.min(x, a.right)) - x, Math.max(a.top, Math.min(y, a.bottom)) - y) < b.width / 2 - 1
    }
    return labels.flatMap((one, i) => {
      const at = box(one)
      return [
        ...labels.slice(i + 1).filter((other) => meet(at, box(other))),
        ...seen('.map-name').filter((other) => meet(at, box(other))),
        ...seen('.map-planet, .map-sun, .map-planet > .sign').filter((other) => round(at, box(other))),
        ...(at.left < sky.left - 1 || at.right > sky.right + 1 || at.top < sky.top - 1 || at.bottom > sky.bottom + 1 ? [one] : []),
      ].map((other) => `${one.textContent} / ${other.textContent}`)
    })
  })

/** How long a slow machine without a graphics chip may take to draw what a test waits for. */
const DRAWN = { timeout: 20_000 }

/** Every planet stands where it belongs. */
const landed = (page: Page) =>
  expect.poll(() => page.evaluate(() => document.querySelectorAll('.map-planet').length > 5 && [...document.querySelectorAll('.map-planet')].every((one) => !one.getAnimations().length)), DRAWN).toBe(true)

// Breaks: leave out the walls round the sky, the discs, the red signs or what is covered; cut a name inside a word; or
// draw no names below a zoom.
for (const [size, width, height] of [['phone', 390, 844], ['laptop', 1280, 800]] as const)
  test(`the first view on a ${size} names the nearest tasks, and no name lies on another`, async ({ company, page }, info) => {
    await page.setViewportSize({ width, height })
    many(company)
    await company.open()
    await expect.poll(() => names(page).count()).toBeGreaterThan(5)
    await expect.poll(() => names(page).first().evaluate((one) => one.getBoundingClientRect().height)).toBeGreaterThan(12)
    await landed(page)
    // The head of the page grows by a line as its answers come, and the names follow the sky a picture later.
    await expect.poll(() => faults(page), DRAWN).toEqual([])
    // One that is cut ends after a whole word.
    const cut = (await names(page).allTextContents()).filter((one) => one.endsWith('…')).map((one) => one.slice(0, -1))
    expect(cut).not.toEqual([])
    for (const one of cut) expect(TITLES.some((title) => title.startsWith(one) && /^[ ,:]/.test(title.slice(one.length))), one).toBe(true)
    await page.screenshot({ path: info.outputPath('names.png') })
    await page.getByRole('button', { name: 'Whole map' }).click()
    await expect.poll(() => names(page).count()).toBeGreaterThan(5)
    await expect.poll(() => faults(page)).toEqual([])
  })

// Break: do not listen for a click on the name.
test('a press on the name of a task opens it', async ({ company, page }) => {
  many(company)
  await company.open()
  await names(page).filter({ hasText: 'Garden shop' }).click()
  await expect(page.getByRole('dialog', { name: 'Garden shop' })).toBeVisible()
})

// Break: let the title of a planet run on over three lines.
test('close by, a long title stands inside its planet', async ({ company, page }) => {
  await page.setViewportSize({ width: 1280, height: 800 })
  many(company)
  await company.open()
  const planet = page.locator('.map-planet', { hasText: LONG })
  await planet.focus()
  await page.keyboard.press('Shift+Tab')
  await page.keyboard.press('Tab')
  for (let i = 0; i < 2; i++) await page.getByRole('button', { name: 'Larger' }).click()
  await expect(planet.locator('strong')).toBeVisible()
  await expect(names(page)).toHaveCount(0)
  const out = await planet.evaluate((ball) => {
    const { bottom, height } = ball.getBoundingClientRect()
    const words = ball.querySelector('strong')!.getBoundingClientRect()
    return { below: words.bottom - (bottom - height * 0.04), lines: words.height > 0 }
  })
  expect(out.lines).toBe(true)
  expect(out.below).toBeLessThanOrEqual(0)
})

// Break: place the arrow without a look at what stands over the page.
test('no arrow at the edge lies under the button of what waits', async ({ company, page }) => {
  await page.setViewportSize({ width: 1280, height: 800 })
  many(company)
  await company.open()
  const needs = page.locator('#needs')
  await expect(needs).toBeVisible()
  // A zoom of the sky before the tasks are there is undone by their first view.
  await landed(page)
  for (let i = 0; i < 3; i++) await page.getByRole('button', { name: 'Larger' }).click()
  // Which side has one depends on where the tasks came to lie.
  const arrow = page.locator('.map-edge:visible').first()
  await expect(arrow).toBeVisible()
  const side = (await arrow.getAttribute('class'))!.match(/map-(left|right|up|down)/)![0]
  const { x, y } = (await arrow.boundingBox())!
  await needs.evaluate((button, { x, y }) => Object.assign(button.style, { left: `${x + 10}px`, top: `${y + 10}px`, right: 'auto', bottom: 'auto', transform: 'none' }), { x, y })
  await page.getByRole('button', { name: 'Smaller' }).click()
  await page.getByRole('button', { name: 'Larger' }).click()
  // An arrow that is not there yet is not clear either.
  const clear = () => page.evaluate((side) => {
    const [a, b] = [`.${side}`, '#needs'].map((one) => document.querySelector(one)!.getBoundingClientRect()) as [DOMRect, DOMRect]
    return a.width > 0 && (a.left >= b.right || b.left >= a.right || a.top >= b.bottom || b.top >= a.bottom)
  }, side)
  await expect.poll(clear).toBe(true)
})

// Break: let the button push an arrow to its nearer side, whether or not the page has room there.
test('an arrow at the edge that gives way to the button stands whole on the page', async ({ company, page }) => {
  await page.setViewportSize({ width: 1440, height: 900 })
  many(company)
  await company.open()
  await expect(page.locator('#needs')).toBeVisible()
  await landed(page)
  for (let i = 0; i < 3; i++) await page.getByRole('button', { name: 'Larger' }).click()
  await expect(page.locator('.map-edge:is(.map-left, .map-right):visible').first()).toBeVisible()
  // The button comes to lie over the arrow, with its middle on the arrow's inner side and too little room beyond it.
  const side = await page.evaluate(() => {
    const arrow = [...document.querySelectorAll<HTMLElement>('.map-left, .map-right')].find((one) => one.offsetWidth)!
    const [a, map] = [arrow, arrow.parentElement!].map((one) => one.getBoundingClientRect()) as [DOMRect, DOMRect]
    const [before, after] = [a.top - map.top, map.bottom - a.bottom]
    const [short, long] = [a.height - 30, 2 * Math.min(before, after) + 60]
    const height = Math.max(20, long - short)
    const top = before < after ? map.top + short : map.bottom - short - height
    Object.assign(document.querySelector<HTMLElement>('#needs')!.style, { left: `${a.left}px`, top: `${top}px`, height: `${height}px`, right: 'auto', bottom: 'auto', transform: 'none' })
    return arrow.classList.contains('map-left') ? '.map-left' : '.map-right'
  })
  await page.getByRole('button', { name: 'Smaller' }).click()
  await page.getByRole('button', { name: 'Larger' }).click()
  const stands = () => page.evaluate((side) => {
    const [a, b, map] = [side, '#needs', '.map'].map((one) => document.querySelector(one)!.getBoundingClientRect()) as [DOMRect, DOMRect, DOMRect]
    return { clear: a.width > 0 && (a.top >= b.bottom || b.top >= a.bottom), whole: a.top >= map.top && a.bottom <= map.bottom }
  }, side)
  await expect.poll(stands).toEqual({ clear: true, whole: true })
})

// Break: cut the names when their tasks come, not when the map is drawn.
test('names are cut at a word on a map that is opened later', async ({ company, page }) => {
  await page.setViewportSize({ width: 390, height: 844 })
  many(company)
  await company.open('/#priorities')
  await expect(page.getByRole('heading', { name: 'Now' })).toBeVisible()
  await page.getByRole('link', { name: 'Tasks' }).click()
  await expect(names(page).filter({ hasText: /^Phone testing.*…$/ })).toHaveCount(1)
  expect(await faults(page)).toEqual([])
})

// Break: measure a name that has no size.
test('a task that comes while another view is open has its name on the map', async ({ company, page }) => {
  const { tasks } = company.answers['page.tasks']!
  await page.setViewportSize({ width: 390, height: 844 })
  await company.open()
  await expect(page.locator('.map-label').first()).toBeVisible()
  await page.getByRole('link', { name: 'Priorities' }).click()
  tasks.push({ ...tasks[0]!, id: 'T-0009', title: 'Came later' })
  company.move('store')
  await expect(page.locator('#priorities').getByRole('button', { name: 'Came later' })).toBeVisible()
  await page.getByRole('link', { name: 'Tasks' }).click()
  const name = page.locator('.map-label', { hasText: 'Came later' })
  await expect(name).toBeVisible()
  await expect.poll(() => name.evaluate((one) => one.clientWidth)).toBeGreaterThan(30)
})

// Break: name a planet while it is on its way.
test('a planet that glides to another orbit has its name when it lands', async ({ company, page }) => {
  test.slow()
  await page.setViewportSize({ width: 1280, height: 800 })
  many(company)
  await company.open()
  await landed(page)
  await page.getByRole('button', { name: 'Whole map' }).click()
  // The view has come to rest: on its way it hides names too.
  await expect.poll(() => page.locator('.map-world').evaluate(async (world: HTMLElement) => {
    const before = world.style.transform
    for (let i = 0; i < 5; i++) await new Promise(requestAnimationFrame)
    return world.style.transform === before
  }), DRAWN).toBe(true)
  await expect(names(page).filter({ hasText: 'Trains' })).toBeVisible()
  const planet = page.locator('.map-planet', { hasText: 'Trains' })
  // A glide this long stands still, and is stepped by hand: so nothing depends on how fast pictures come.
  await planet.evaluate((planet: HTMLElement) => { planet.style.transitionDuration = '9999s' })
  company.answers['page.tasks']!.tasks.find(({ title }) => title === 'Trains')!.orbit = 'later'
  company.move('store')
  await expect.poll(() => planet.evaluate((planet) => planet.getAnimations().length), DRAWN).toBe(1)
  for (const share of [0.1, 0.5, 0.9]) {
    await planet.evaluate(async (planet, share) => {
      const glide = planet.getAnimations()[0]!
      glide.currentTime = Number(glide.effect!.getComputedTiming().endTime) * share
      for (let i = 0; i < 2; i++) await new Promise(requestAnimationFrame)
    }, share)
    await expect(page.locator('.map-label', { hasText: 'Trains' })).toHaveClass(/map-unseen/)
  }
  await planet.evaluate((planet) => planet.getAnimations()[0]!.finish())
  await expect(names(page).filter({ hasText: 'Trains' })).toBeVisible()
})
