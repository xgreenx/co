// The space in 3D. A picture is drawn by the processor here and may take seconds: it is small, nothing asks how fast it
// is, and a test that only reads words has the browser draw nothing.

import type { Page } from '@playwright/test'
import { bend } from '../space/look/creatures/herd.js'
import { Vector3 } from '../three/three.js'
import { type Company, drawNothing, expect as soon, tab, test } from './open.js'

test.use({ viewport: { width: 900, height: 600 } })
test.beforeEach(() => test.slow())
const expect = soon.configure({ timeout: 30_000 })

const title = (page: Page, id: string) => page.locator(`.space-title[data-task="${id}"]`)
const seen = (page: Page, id: string) => page.locator(`.space-title[data-task="${id}"]:not(.space-unseen)`)

async function middle(page: Page, selector: string) {
  const box = (await page.locator(selector).boundingBox())!
  return { x: box.x + box.width / 2, y: box.y + box.height / 2 }
}

/** Opens the space and waits for its first picture; `painted` for a test that looks at more than words. */
async function enter(page: Page, painted = false) {
  if (!painted) await page.evaluate(drawNothing)
  await page.getByRole('button', { name: 'In 3D' }).click()
  await expect(page.locator('.space-sky canvas')).toBeVisible()
  await expect(seen(page, 'T-0001')).toBeVisible()
  // Until then all words lie in the corner.
  await expect.poll(async () => (await title(page, 'T-0001').boundingBox())!.x).toBeGreaterThan(0)
}

test('the space shows every task and counts what waits', async ({ company, page }, info) => {
  await company.open()
  await enter(page, true)
  await expect(page.locator('.space-sun')).toHaveText('5wait on you')
  await expect(page.locator('#needs')).toHaveText('5')
  await expect(page.locator('#count')).toBeHidden()
  for (const id of ['T-0001', 'T-0002', 'T-0003', 'T-0004', 'T-0005']) await expect(seen(page, id)).toBeVisible()
  await expect(title(page, 'T-0001')).toHaveText(/Garden shop72%/)
  await expect(page.locator('.space-arrow:visible')).toHaveCount(0)
  await page.screenshot({ path: info.outputPath('space.png') })
})

// Break: let `marked()` in marks.js look at `asks` alone, or `past()` answer 0: a mark then takes its planet's name away.
test('a red mark stands beside what waits on the owner and what is blocked', async ({ company, page }, info) => {
  const [, , , fourth] = company.answers['page.tasks']!.tasks
  fourth!.blockers = [{ id: 'B1', by: 'dev-1', what: 'The key', to: 'dev-2', since: '2026-05-04T10:35:00Z' }]
  await company.open()
  await enter(page)
  await expect(page.getByRole('img', { name: 'Waits on you' })).toHaveCount(2)
  const mark = page.getByRole('img', { name: 'Blocked' })
  await expect(mark).toBeVisible()
  await expect(mark).not.toHaveClass(/space-unseen/)
  for (const { id } of company.answers['page.tasks']!.tasks) await expect(seen(page, id)).toBeVisible()
  // It is nearer to its own planet's words than to any other's.
  const at = (await mark.boundingBox())!
  const nearest = await page.locator('.space-title[data-task]').evaluateAll((all, { x, y }) => {
    const away = (one: Element) => {
      const box = one.getBoundingClientRect()
      return Math.hypot(Math.max(box.left - x, x - box.right, 0), Math.max(box.top - y, y - box.bottom, 0))
    }
    return (all as HTMLElement[]).sort((a, b) => away(a) - away(b))[0]!.dataset.task
  }, { x: at.x + at.width / 2, y: at.y + at.height / 2 })
  expect(nearest).toBe(fourth!.id)
  await page.screenshot({ path: info.outputPath('marks.png') })
})

// Break: leave the sun out of the discs that a name keeps off.
test('no name lies on the sun', async ({ company, page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' })
  await company.open()
  await enter(page)
  const words = (await page.locator('.space-sun').boundingBox())!
  // The sun stands left of its words; a press on it brings it to the middle.
  await page.mouse.click(words.x - 12, words.y + words.height / 2)
  const { width, height } = page.viewportSize()!
  const at = { x: width / 2, y: height / 2 }
  const drag = async (x: number, y: number) => {
    await page.mouse.move(width / 4, height * 0.7)
    await page.mouse.down({ button: 'right' })
    await page.mouse.move(width / 4 + x, height * 0.7 + y, { steps: 4 })
    await page.mouse.up({ button: 'right' })
  }
  // From the side the planets pass before the sun and behind it.
  await drag(0, -290)
  await page.mouse.move(at.x, at.y)
  for (let i = 0; i < 4; i++) await page.mouse.wheel(0, 300)
  const on = () => page.locator('.space-title:not(.space-sun, .space-unseen)').evaluateAll((all, { x, y }) => all.filter((one) => {
    const { left, right, top, bottom } = one.getBoundingClientRect()
    return Math.hypot(Math.max(left - x, 0, x - right), Math.max(top - y, 0, y - bottom)) < 15
  }).map((one) => one.textContent), at)
  for (let i = 0; i < 40; i++) {
    await drag(40, 0)
    await expect.poll(on).toEqual([])
  }
})

test('the head lies over the space, its buttons in one bar at the bottom left', async ({ company, page }) => {
  await company.open()
  const { width, height } = page.viewportSize()!
  const bar = page.locator('#rest')
  const stop = page.getByRole('button', { name: 'Stop all work' })
  await enter(page)
  expect(await page.locator('.space-sky').boundingBox()).toEqual({ x: 0, y: 0, width, height })
  await expect(bar.getByRole('button', { name: 'Whole space' })).toBeVisible()
  await expect(stop).toBeVisible()
  const low = (await bar.boundingBox())!
  expect(low.x).toBeLessThan(30)
  expect(low.y + low.height).toBeGreaterThan(height - 30)
  // No name stands under the head's glass.
  const glass = await page.locator('header > :visible').evaluateAll((all) => all.map((one) => one.getBoundingClientRect().toJSON() as DOMRect))
  const names = await page.locator('.space-title:not(.space-unseen)').evaluateAll((all) => all.map((one) => one.getBoundingClientRect().toJSON() as DOMRect))
  const under = names.filter((name) => glass.some((one) => name.left < one.right && one.left < name.right && name.top < one.bottom && one.top < name.bottom))
  expect(under).toEqual([])

  // Every other view keeps its head at the top.
  await company.see('Roles')
  await expect(page.getByRole('button', { name: 'Whole space' })).toBeHidden()
  await expect.poll(async () => (await stop.boundingBox())!.y).toBeLessThan(height / 4)
})

/** So far over its words is the middle of a planet with members at work, px: the words keep off their ring. */
const OVER = 37

/** Break: open the card alone, and the space behind it stays far. */
test('a press opens the task of a planet and flies there', async ({ company, page }, info) => {
  // Few enough parts for a planet: a press on a star flies into it.
  company.answers['page.tasks']!.tasks[0].filled = { done: 6, all: 8 }
  await company.open()
  await enter(page, true)
  const words = await middle(page, '.space-title[data-task="T-0001"]')
  const box = (await title(page, 'T-0001').boundingBox())!
  await page.mouse.click(words.x, box.y - OVER)
  await expect(page.getByRole('dialog', { name: 'Garden shop' })).toBeVisible()
  await page.keyboard.press('Escape')
  await expect(page.getByRole('dialog')).toBeHidden()
  // Close by, its name stays; the others and the sun lie outside, each with its arrow.
  const arrows = page.locator('.space-arrow:visible')
  await expect(arrows).toHaveCount(5)
  await expect(seen(page, 'T-0001')).toBeVisible()
  // None lies under the button of what waits, wherever that stands.
  const { x, y } = (await arrows.first().boundingBox())!
  const needs = page.locator('#needs')
  await needs.evaluate((button, inset) => { Object.assign(button.style, { inset, transform: 'none' }) }, `${y}px auto auto ${x}px`)
  await expect
    .poll(() => page.evaluate(() => {
      const button = document.querySelector('#needs')!.getBoundingClientRect()
      const under = ({ left, right, top, bottom }: DOMRect) => left < button.right && button.left < right && top < button.bottom && button.top < bottom
      return [...document.querySelectorAll('.space-arrow:not([hidden])')].filter((one) => under(one.getBoundingClientRect())).length
    }))
    .toBe(0)
  await needs.evaluate((button) => button.removeAttribute('style'))
  await page.screenshot({ path: info.outputPath('near.png') })
})

for (const id of ['T-0001', 'T-0002', 'T-0003', 'T-0004', 'T-0005']) {
  test(`the wheel over the words of ${id} comes close to it`, async ({ company, page }) => {
    await company.open()
    await enter(page)
    const words = await middle(page, `.space-title[data-task="${id}"]`)
    await page.mouse.move(words.x, words.y)
    for (let i = 0; i < 60; i++) await page.mouse.wheel(0, -60)
    await expect(page.locator('.space-title[data-task]:not(.space-unseen)')).toHaveCount(1)
    await expect(seen(page, id)).toBeVisible()
  })
}

const WAYS = [['to a planet', 8, 5], ['into a big task', 25, 1]] as const
// Break: draw all at once in `warm`, or don't wait for the chip after a painted piece.
for (const [to, parts, arrows] of WAYS) test(`the chip gets one new program at a time, and none at the first way ${to}`, async ({ company, page }) => {
  company.answers['page.tasks']!.tasks[0].filled = { done: 6, all: parts }
  await page.addInitScript(() => {
    // What is painted once, into a picture of its own, uses programs too: only those that draw on the screen count.
    let screen = true
    const bind = WebGL2RenderingContext.prototype.bindFramebuffer
    WebGL2RenderingContext.prototype.bindFramebuffer = function (kind, picture) {
      screen = picture === null
      bind.call(this, kind, picture)
    }
    const used = new Set<WebGLProgram>()
    const drawn = new Set<WebGLProgram>()
    // The new ones since the page last waited until the chip was done, and the most there ever were.
    let [fresh, most, whole] = [0, 0, false]
    const use = WebGL2RenderingContext.prototype.useProgram
    WebGL2RenderingContext.prototype.useProgram = function (program) {
      if (program && screen) used.add(program)
      // What is drawn ahead goes into one dot.
      if (program && screen && !this.isEnabled(this.SCISSOR_TEST)) whole = true
      if (program && !drawn.has(program)) most = Math.max(most, ++fresh)
      if (program) drawn.add(program)
      use.call(this, program)
    }
    const mark = WebGL2RenderingContext.prototype.fenceSync
    WebGL2RenderingContext.prototype.fenceSync = function (...how) {
      fresh = 0
      return mark.apply(this, how)
    }
    Object.assign(window, { programs: () => used.size, most: () => most, whole: () => whole })
  })
  const programs = () => page.evaluate(() => (window as unknown as { programs(): number }).programs())
  await company.open()
  await enter(page, true)
  await page.waitForFunction(() => (window as unknown as { whole(): boolean }).whole())
  const before = await programs()
  const words = await middle(page, '.space-title[data-task="T-0001"]')
  await page.mouse.click(words.x, (await title(page, 'T-0001').boundingBox())!.y - OVER)
  await expect(page.locator('.space-arrow:visible')).toHaveCount(arrows)
  expect(await programs()).toBe(before)
  expect(await page.evaluate(() => (window as unknown as { most(): number }).most())).toBe(1)
})

test('after a pause the wheel goes on to the same planet', async ({ company, page }) => {
  await company.open()
  await enter(page)
  const words = await middle(page, '.space-title[data-task="T-0003"]')
  await page.mouse.move(words.x, words.y)
  for (let i = 0; i < 60; i++) {
    // By then the planet is on its way to the middle, and nothing is at the pointer.
    if (i === 6) await page.waitForTimeout(600)
    await page.mouse.wheel(0, -60)
  }
  await expect(page.locator('.space-title[data-task]:not(.space-unseen)')).toHaveCount(1)
  await expect(seen(page, 'T-0003')).toBeVisible()
})

test('an arrow leads to what lies outside, and one key back', async ({ company, page }) => {
  // Else the planets travel on, and on a slow machine the arrow never stands still for the press.
  await page.emulateMedia({ reducedMotion: 'reduce' })
  await company.open()
  await enter(page)
  await page.locator('.space-sky').focus()
  for (let i = 0; i < 6; i++) await page.keyboard.press('+')
  await page.locator('.space-arrow', { hasText: 'Garden shop · 2' }).click()
  const arrow = page.locator('.space-arrow.space-asks', { hasText: 'wait on you' })
  await arrow.click()
  await expect(page.locator('.space-sun:not(.space-unseen)')).toBeVisible()
  await page.getByRole('button', { name: 'Whole space' }).click()
  await expect(page.locator('.space-arrow:visible')).toHaveCount(0)
  await expect(seen(page, 'T-0003')).toBeVisible()
})

test('a drag and a held key fly, and the space is seen from below', async ({ company, page }) => {
  await company.open()
  await enter(page)
  const sun = async () => (await page.locator('.space-sun').boundingBox())!
  const sky = (await page.locator('.space-sky').boundingBox())!
  const from = { x: sky.x + 40, y: sky.y + sky.height - 90 }
  const drag = async (right: number, down: number) => {
    await page.mouse.move(from.x, from.y)
    await page.mouse.down()
    await page.mouse.move(from.x + right, from.y + down, { steps: 4 })
    await page.mouse.up()
  }
  const before = await sun()
  await drag(120, 0)
  await expect.poll(async () => Math.abs((await sun()).x - before.x - 120)).toBeLessThan(12)
  await page.keyboard.down('d')
  await expect.poll(async () => (await sun()).x).toBeLessThan(before.x)
  await page.keyboard.up('d')
  await page.keyboard.press('0')
  await expect.poll(async () => Math.abs((await sun()).x - before.x)).toBeLessThan(3)
  // From below, what stood lowest stands highest.
  const ids = ['T-0001', 'T-0002', 'T-0003', 'T-0004', 'T-0005']
  const down = async (id: string) => (await title(page, id).boundingBox())!.y - (await sun()).y
  const downs = await Promise.all(ids.map(down))
  const lowest = ids[downs.indexOf(Math.max(...downs))]
  await page.keyboard.down('Shift')
  for (let i = 0; i < 3; i++) await drag(0, -300)
  await page.keyboard.up('Shift')
  await expect.poll(() => down(lowest)).toBeLessThan(-60)
  await expect(seen(page, lowest)).toBeVisible()
})

test('a key that is let go under Cmd stops', async ({ company, page }) => {
  await company.open()
  await enter(page)
  const x = async () => (await middle(page, '.space-sun')).x
  const before = await x()
  const key = (type: string, init: { code: string; key: string; metaKey?: boolean }) =>
    page.evaluate(([type, init]) => void document.body.dispatchEvent(new KeyboardEvent(type, { ...init, bubbles: true })), [type, init] as const)
  await key('keydown', { code: 'KeyD', key: 'd' })
  await expect.poll(x).toBeLessThan(before - 20)
  await key('keydown', { code: 'MetaLeft', key: 'Meta', metaKey: true })
  // Else the sun would be out of the picture by then.
  await page.waitForTimeout(1500)
  await expect(page.locator('.space-sun:not(.space-unseen)')).toBeVisible()
})

test('one finger turns the space, two shift it and come closer', async ({ browserName, company, page }) => {
  test.skip(browserName !== 'chromium', 'only Chromium lets a test put two fingers down')
  await company.open()
  await enter(page)
  const cdp = await page.context().newCDPSession(page)
  await cdp.send('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 2 })
  const sky = (await page.locator('.space-sky').boundingBox())!
  const low = sky.y + sky.height - 120
  const touch = async (type: 'touchStart' | 'touchMove' | 'touchEnd', ...at: [number, number][]) => {
    await cdp.send('Input.dispatchTouchEvent', { type, touchPoints: at.map(([x, y], id) => ({ x: sky.x + x, y, id })) })
  }
  const at = (selector: string) => middle(page, selector)
  const apart = async () => {
    const [sun, planet] = [await at('.space-sun'), await at('.space-title[data-task="T-0002"]')]
    return { x: planet.x - sun.x, y: planet.y - sun.y }
  }
  const [sun, before] = [await at('.space-sun'), await apart()]
  await touch('touchStart', [200, low])
  for (let i = 1; i <= 8; i++) await touch('touchMove', [200 + i * 30, low])
  await touch('touchEnd')
  await expect.poll(async () => Math.hypot((await apart()).x - before.x, (await apart()).y - before.y)).toBeGreaterThan(40)
  // Its words may change their side; a shift would carry it the finger's 240.
  const turned = await at('.space-sun')
  expect(Math.abs(turned.x - sun.x)).toBeLessThan(120)
  await touch('touchStart', [400, low], [500, low])
  for (let i = 1; i <= 8; i++) await touch('touchMove', [400 + i * 12, low], [500 + i * 12, low])
  await touch('touchEnd')
  await expect.poll(async () => (await at('.space-sun')).x - turned.x).toBeGreaterThan(60)
  await expect(page.locator('.space-arrow:visible')).toHaveCount(0)
  await touch('touchStart', [400, low], [500, low])
  for (let i = 1; i <= 8; i++) await touch('touchMove', [400 - i * 18, low], [500 + i * 18, low])
  await touch('touchEnd')
  await expect(page.locator('.space-arrow:visible').first()).toBeVisible()
})

test('the keyboard reaches every task and opens it', async ({ company, page }) => {
  await company.open()
  await enter(page)
  await title(page, 'T-0004').focus()
  await tab(page)
  await expect(title(page, 'T-0005')).toBeFocused()
  await page.keyboard.press('Enter')
  await expect(page.getByRole('dialog', { name: 'Choir plan' })).toBeVisible()
})

test('a new answer changes a planet and leaves the view', async ({ company, page }) => {
  await company.open()
  await enter(page)
  company.answers['page.tasks']!.tasks[0].filled = { done: 19, all: 25 }
  company.answers['page.tasks']!.tasks.pop()
  company.move('prs')
  await expect(title(page, 'T-0001')).toHaveText(/76%/)
  await expect(title(page, 'T-0005')).toHaveCount(0)
  await expect(page.locator('.space-arrow:visible')).toHaveCount(0)
})

test('a planet that went and came back is painted again', async ({ company, page }) => {
  await company.open()
  const painted = await page.evaluate(async (tasks) => {
    const [{ space }, { plain }] = await Promise.all(['/space/space.js', '/space/look/plain.js'].map((file) => import(file)))
    let count = 0
    const planet = (of: object) => ({ ...plain.planet(of), paint: async () => { count++ } })
    const place = document.body.appendChild(document.createElement('div'))
    const sky = (of: object) => ({ ...plain.sky(of), paint: undefined })
    const shape = space(place, () => {}, { bar: place, over: [] }, () => {}, { ...plain, planet, sky })
    const after: number[] = []
    for (const answer of [tasks, tasks, undefined, tasks]) {
      shape.update({ tasks: answer })
      await new Promise((done) => setTimeout(done))
      after.push(count)
    }
    shape.close()
    return after
  }, company.answers['page.tasks'])
  // Two of the five are stars, which need no picture.
  expect(painted).toEqual([3, 3, 3, 6])
})

// Break: leave `z-index` out of `.space-sun`.
test('no mark stands over the number that waits', async ({ company, page }) => {
  await company.open()
  await enter(page)
  const sun = await middle(page, '.space-sun')
  const top = await page.locator('.space-sun').evaluate((it, { x, y }) => {
    const mark = document.querySelector<HTMLElement>('.space-mark')!.cloneNode(true) as HTMLElement
    it.parentElement!.append(mark)
    mark.hidden = false
    mark.classList.remove('space-unseen')
    Object.assign(mark.style, { transform: 'none', left: `${it.getBoundingClientRect().x}px`, width: '20rem', height: '100%', pointerEvents: 'auto' })
    return document.elementsFromPoint(x, y).findIndex((one) => it.contains(one)) < document.elementsFromPoint(x, y).indexOf(mark)
  }, sun)
  expect(top).toBe(true)
})

test('what happened to the tasks and what was decided is read in 3D alone, and only as it moved', async ({ company, page }) => {
  await company.open()
  await expect(page.locator('#read')).toContainText('Read at')
  const before = company.reads()
  for (const read of ['page.day', 'page.decisions']) expect(before).not.toContain(read)
  await enter(page)
  const all: string[] = []
  await expect.poll(() => (all.push(...company.reads()), all.toSorted())).toEqual(['page.day', 'page.decisions'])
  // The only form of a moment that the server reads.
  expect(company.queries['page.day']).toMatch(/^\?since=\d{4}-\d\d-\d\dT\d\d%3A\d\d%3A\d\d%2B00%3A00$/)
  company.move('mail')
  await expect.poll(() => company.reads()).toEqual(['msg.traffic'])
})

// Break: put the name at a share of `MEMBER` again.
test('a name stands below the lowest part of its member', async ({ company, page }) => {
  await company.open()
  const below = await page.evaluate(async () => {
    const names = '/space/names.js'
    const { names: named }: typeof import('../space/names.js') = await import(names)
    const V = { eye: { near: 0.1 }, size: { w: 900, h: 900 }, room: { left: 0, right: 0 }, seen: () => ({ x: 450, y: 450, deep: 50, unit: 20 }) }
    const at = { x: 0, y: 0, z: 0 }
    const [title] = named(document.body)([{ name: 'dev-1', at, reach: 3 }], V as never)
    return title!.spots.find(({ up }) => up === 0)!.y
  })
  expect(below).toBeGreaterThanOrEqual(450 + 3 * 20)
})

// Break: round the emblem's place, or leave out `zIndex`.
test('an emblem moves as its member does, behind the emblem of a nearer one', async ({ company, page }) => {
  await company.open()
  const [steps, order, gone] = await page.evaluate(async () => {
    const file = '/space/signs.js'
    const { signs }: typeof import('../space/signs.js') = await import(file)
    const V = { eye: { near: 0.1 }, size: { w: 900, h: 900 }, seen: ({ x, y, z }: { x: number, y: number, z: number }) => ({ x, y, deep: z, unit: 20 }) }
    const layer = document.body.appendChild(document.createElement('div'))
    const draw = signs(layer)
    const one = (name: string, x: number, z: number) => ({ name, at: { x, y: 400, z }, sign: 'crown', rests: false, close: 0 })
    draw([one('a', 400, 50)], V as never)
    const moves = layer.firstElementChild as HTMLElement
    const left = () => Number(/translate\(([-\d.]+)px/.exec(moves.style.transform)![1])
    const places = [400, 400.3, 400.6, 401.1].map((x) => {
      draw([one('a', x, 50), one('b', 410, 40)], V as never)
      return left() - x
    })
    const order = [...layer.children].map((sign) => Number((sign as HTMLElement).style.zIndex))
    draw([one('b', 410, 40)], V as never)
    return [places.map((place) => place - places[0]!), order, layer.childElementCount]
  })
  for (const step of steps) expect(Math.abs(step)).toBeLessThan(0.01)
  expect(new Set(order)).toEqual(new Set([-1, -2]))
  expect(gone).toBe(1)
})

// Break: leave out the least size of a name, or the names.
test('a member has its name near by, and none from far', async ({ company, page }) => {
  await company.open()
  const { 'page.tasks': tasks, 'page.members': members } = company.answers
  const [far, near] = await page.evaluate(async (parts) => {
    const files = ['/space/space.js', '/space/look/plain.js']
    const [{ space }, { plain }] = await Promise.all(files.map((file) => import(file)))
    // A picture each tenth of a second of its own time, and nothing is painted: right at the planet a member flies out of
    // the window and comes round again, which takes up to 200 pictures.
    let now = performance.now()
    let pictures = 0
    const later = window.setTimeout.bind(window)
    window.requestAnimationFrame = (draw) => later(() => draw((now += 100)))
    window.setTimeout = ((then: () => void) => later(then)) as typeof window.setTimeout
    const flock = () => ({ ...plain.flock(), frame: (fliers: unknown[]) => (pictures++, fliers.map(() => 0)) })
    const sky = (of: { radius: number }) => ({ ...plain.sky(of), paint: () => new Promise(() => {}) })
    const place = document.body.appendChild(document.createElement('div'))
    place.style.cssText = 'position:fixed;inset:0;width:900px;height:600px'
    const shape = space(place, () => {}, { bar: place, over: [] }, () => {}, { ...plain, flock, sky })
    shape.update(parts)
    shape.live({ day: { events: [], next: null, unread: 0 }, moves: { asks: [], messages: [], more: false } })
    const until = async (over: () => boolean) => {
      while (!over()) await new Promise((done) => later(done))
    }
    const words = '.space-title[data-task="T-0001"]:not(.space-unseen)'
    // The space takes its first view once the browser has told its size, and this one is told right after it.
    await new Promise((told) => new ResizeObserver(told).observe(place))
    const first = pictures
    await until(() => pictures > first + 1 && !!place.querySelector(words))
    const far = place.querySelectorAll('.space-name').length
    const { x, y, width, height } = place.querySelector(words)!.getBoundingClientRect()
    const wheel = { deltaY: -100, clientX: x + width / 2, clientY: y + height / 2, cancelable: true }
    for (let i = 0; i < 60; i++) place.querySelector('.space-sky')!.dispatchEvent(new WheelEvent('wheel', wheel))
    const from = pictures
    const named = () => [...place.querySelectorAll('.space-name:not(.space-unseen)')].some((one) => one.textContent === 'dev-1')
    await until(() => named() || pictures > from + 600)
    const near = named()
    shape.close()
    return [far, near]
  }, { tasks, members })
  expect(far).toBe(0)
  expect(near).toBe(true)
})

test('a member flies to the task whose row it takes', async ({ company, page }) => {
  await company.open()
  const { 'page.tasks': tasks, 'page.members': members } = company.answers
  const states = await page.evaluate(async (parts) => {
    const files = ['/space/space.js', '/space/look/plain.js', '/three/three.js']
    const [{ space }, { plain }, { Group }] = await Promise.all(files.map((file) => import(file)))
    // A picture each tenth of a second of its own time, as fast as they are drawn: a member may wait 20 s for its ring to lead the right way.
    let now = performance.now()
    const later = window.setTimeout.bind(window)
    window.requestAnimationFrame = (draw) => later(() => draw((now += 100)))
    window.setTimeout = ((then: () => void) => later(then)) as typeof window.setTimeout
    const seen = new Set<string>()
    let pictures = 0
    const frame = (fliers: { name: string, state: string }[]) => {
      pictures++
      for (const { name, state } of fliers) if (name === 'dev-1') seen.add(state)
      return fliers.map(() => 0)
    }
    const flock = () => ({ object: new Group(), frame, close() {} })
    const place = document.body.appendChild(document.createElement('div'))
    place.style.cssText = 'position:fixed;width:200px;height:120px'
    const shape = space(place, () => {}, { bar: place, over: [] }, () => {}, { ...plain, flock })
    const moves = { asks: [], messages: [], more: false }
    shape.update(parts)
    shape.live({ day: { events: [], next: null, unread: 0 }, moves })
    const until = async (over: () => boolean) => {
      while (!over()) await new Promise((done) => later(done, 10))
    }
    await until(() => pictures > 5)
    const before = [...seen]
    const all = parts.tasks!.tasks
    const rows = all.flatMap((task) => {
      const its = task.rows.filter(({ owners }) => owners.includes('dev-1'))
      task.rows = task.rows.filter((row) => !its.includes(row))
      return its
    })
    all.find(({ id }) => id === 'T-0004')!.rows.push(...rows)
    shape.update(parts)
    const from = pictures
    await until(() => seen.has('way') || pictures > from + 250)
    shape.close()
    return [before, [...seen]]
  }, { tasks, members })
  expect(states).toEqual([['work'], ['work', 'way']])
})

// Break: let a rest go up to `PICTURES.most`.
test('at rest members circle in at most 20 pictures a second, and a touch brings the full pace', async ({ company, page }) => {
  test.slow()
  await company.open()
  const { 'page.tasks': tasks, 'page.members': members, 'page.look': look } = company.answers
  const [touched, rest, again] = await page.evaluate(async (parts) => {
    const files = ['/space/space.js', '/space/look/plain.js']
    const [{ space }, { plain }] = await Promise.all(files.map((file) => import(file)))
    // A picture each tenth of a second of its own time. What is kept is how long the space would wait for the next one.
    let now = performance.now()
    const later = window.setTimeout.bind(window)
    window.requestAnimationFrame = (draw) => later(() => draw((now += 100)))
    performance.now = () => now
    let waits: number[] = []
    window.setTimeout = ((then: () => void, ms = 0) => {
      if (ms > 0) waits.push(ms)
      return later(then)
    }) as typeof window.setTimeout
    const place = document.body.appendChild(document.createElement('div'))
    place.style.cssText = 'position:fixed;inset:0;width:1600px;height:1000px'
    // Painting waits too, so nothing is painted.
    const sky = (of: { radius: number }) => ({ ...plain.sky(of), paint: () => new Promise(() => {}) })
    const shape = space(place, () => {}, { bar: place, over: [] }, () => {}, { ...plain, sky })
    shape.update(parts)
    shape.live({ day: { events: [], next: null, unread: 0 }, moves: { asks: [], messages: [], more: false } })
    const quickest = async (seconds: number) => {
      const [from] = [now, (waits = [])]
      while (now < from + seconds * 1000) await new Promise((done) => later(done, 5))
      return Math.round(1000 / (Math.min(...waits) + 10))
    }
    const touch = () => {
      place.querySelector('.space-sky')!.dispatchEvent(new WheelEvent('wheel', { deltaY: -1, clientX: 800, clientY: 500, cancelable: true }))
    }
    await quickest(1)
    touch()
    const touched = await quickest(5)
    await quickest(10)
    let rest = await quickest(10)
    // Its first view, taken once the browser has told its size, is a touch too. On a slow machine it comes this late.
    if (rest > 20) await quickest(10)
    if (rest > 20) rest = await quickest(10)
    touch()
    const again = await quickest(5)
    shape.close()
    return [touched, rest, again]
  }, { tasks, members, look })
  expect(touched).toBeGreaterThanOrEqual(30)
  expect(rest).toBe(20)
  expect(again).toBeGreaterThanOrEqual(30)
})

test('the members start at their tasks also when their answer comes first', async ({ company, page }) => {
  test.slow()
  await company.open()
  const { 'page.tasks': tasks, 'page.members': members } = company.answers
  const states = await page.evaluate(async ({ tasks, members }) => {
    const files = ['/space/space.js', '/space/look/plain.js', '/three/three.js']
    const [{ space }, { plain }, { Group }] = await Promise.all(files.map((file) => import(file)))
    const seen = new Set<string>()
    let pictures = 0
    const frame = (fliers: { state: string }[]) => (pictures++, fliers.map(({ state }) => (seen.add(state), 0)))
    const flock = () => ({ object: new Group(), frame, close() {} })
    const more = async (from = pictures) => {
      while (pictures < from + 3) await new Promise((done) => setTimeout(done, 20))
    }
    const place = document.body.appendChild(document.createElement('div'))
    place.style.cssText = 'position:fixed;inset:0'
    const shape = space(place, () => {}, { bar: place, over: [] }, () => {}, { ...plain, flock })
    shape.update({ members })
    await more()
    shape.update({ members, tasks })
    await more()
    shape.close()
    return [...seen]
  }, { tasks, members })
  expect(states).toContain('work')
  expect(states).not.toContain('way')
})

test('the choice stays, and the flat map is one press away', async ({ company, page }) => {
  await company.open()
  await enter(page)
  await page.reload()
  await expect(seen(page, 'T-0001')).toBeVisible()
  await page.getByRole('button', { name: 'Flat map' }).click()
  await expect(page.locator('.map-planet[data-task="T-0001"]')).toBeVisible()
  await expect(page.locator('.space-sky')).toHaveCount(0)
})

test('the flat map stands in while the browser has taken its 3D away', async ({ company, page }) => {
  await page.addInitScript(() => {
    const real = HTMLCanvasElement.prototype.getContext
    HTMLCanvasElement.prototype.getContext = function (this: HTMLCanvasElement, kind: string, ...rest: unknown[]) {
      const context = Reflect.apply(real, this, [kind, ...rest])
      if (kind === 'webgl2') Object.assign(window, { chip: context.getExtension('WEBGL_lose_context') })
      return context
    } as typeof real
  })
  const chip = (does: 'loseContext' | 'restoreContext') =>
    page.evaluate((name) => (window as unknown as { chip: WEBGL_lose_context }).chip[name](), does)
  await company.open()
  await enter(page, true)
  await chip('loseContext')
  await expect(page.locator('.map-planet[data-task="T-0001"]')).toBeVisible()
  await expect(page.getByRole('button', { name: 'In 3D' })).toBeVisible()
  await chip('restoreContext')
  await expect(seen(page, 'T-0001')).toBeVisible()
  await expect(page.getByRole('button', { name: 'Flat map' })).toBeVisible()
})

test('without 3D the flat map stays and offers nothing else', async ({ company, page }) => {
  await page.addInitScript(() => {
    localStorage.setItem('shape', 'space')
    const real = HTMLCanvasElement.prototype.getContext
    HTMLCanvasElement.prototype.getContext = function (this: HTMLCanvasElement, kind: string, ...rest: unknown[]) {
      return kind.startsWith('webgl') ? null : Reflect.apply(real, this, [kind, ...rest])
    } as typeof real
  })
  await company.open()
  await expect(page.locator('.map-planet[data-task="T-0001"]')).toBeVisible()
  await expect(page.getByRole('button', { name: 'In 3D' })).toBeHidden()
})

/** Has the graphics card move points of a body, each given by its attributes; `size` is a unit's length in dots. */
const moved = (page: Page, size: number, points: Record<string, number[]>[]) =>
  page.evaluate(
    async ([size, points]) => {
      const path = '/space/look/creatures/shaders.js'
      const { BODY }: typeof import('../space/look/creatures/shaders.js') = await import(path)
      const gl = document.createElement('canvas').getContext('webgl2')!
      const program = gl.createProgram()
      const head = `#version 300 es
#define attribute in
#define varying out
uniform mat4 projectionMatrix, modelViewMatrix;
in mat4 instanceMatrix;
in vec3 position, normal;
`
      const paint = '#version 300 es\nprecision highp float;\nout vec4 dot;\nvoid main() { dot = vec4(1.); }'
      for (const [kind, text] of [[gl.VERTEX_SHADER, head + BODY], [gl.FRAGMENT_SHADER, paint]] as const) {
        const shader = gl.createShader(kind)!
        gl.shaderSource(shader, text)
        gl.compileShader(shader)
        if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(shader)!)
        gl.attachShader(program, shader)
      }
      gl.transformFeedbackVaryings(program, ['gl_Position', 'near'], gl.INTERLEAVED_ATTRIBS)
      gl.linkProgram(program)
      if (!gl.getProgramParameter(program, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(program)!)
      gl.useProgram(program)
      const same = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]
      for (const name of ['projectionMatrix', 'modelViewMatrix'])
        gl.uniformMatrix4fv(gl.getUniformLocation(program, name), false, same)
      // The shader takes a body at the eye itself for a thousandth away.
      gl.uniform1f(gl.getUniformLocation(program, 'tall'), size / 1000)
      const matrix = gl.getAttribLocation(program, 'instanceMatrix')
      for (let i = 0; i < 4; i++) gl.vertexAttrib4fv(matrix + i, same.slice(i * 4, i * 4 + 4))
      gl.bindBufferBase(gl.TRANSFORM_FEEDBACK_BUFFER, 0, gl.createBuffer())
      gl.bufferData(gl.TRANSFORM_FEEDBACK_BUFFER, 20, gl.STREAM_READ)
      return points.map((point) => {
        for (const [name, values] of Object.entries(point)) {
          const at = gl.getAttribLocation(program, name)
          if (at >= 0) gl.vertexAttrib4fv(at, [...values, 0, 0, 0].slice(0, 4))
        }
        gl.beginTransformFeedback(gl.POINTS)
        gl.drawArrays(gl.POINTS, 0, 1)
        gl.endTransformFeedback()
        const told = new Float32Array(5)
        gl.getBufferSubData(gl.TRANSFORM_FEEDBACK_BUFFER, 0, told)
        const [x, y, z, , near] = told
        return { at: [x, y, z], near }
      })
    },
    [size, points] as const,
  )

const STILL = { live: [0, 0, 0, 1], self: [0, 0, 0, 0], tissue: [0, 0, 0, 0], normal: [0, 1, 0], limb: [0, 0, 0, 0] }

// Break: change one number in the last lines of `BODY`, or in `bend`.
test('the lamps of a creature move as its body does', async ({ company, page }) => {
  await company.open()
  const poses = [
    { beat: 3, start: 0.6, fold: 0.2, haste: 0.4, ask: 1, off: true },
    { beat: 47, start: 0.1, fold: 0.9, haste: 0.7, ask: 0, off: false },
  ]
  const spots = [[0.8, 0.1, -0.2], [-0.1, 0.3, 0.1], [-1.4, -0.2, 0.3]].flatMap((spot) =>
    poses.map((pose) => ({ spot: new Vector3(...spot), pose })),
  )
  const bodies = await moved(
    page,
    900,
    spots.map(({ spot, pose: { beat, fold, haste, off, ask, start } }) => ({
      ...STILL,
      position: spot.toArray(),
      live: [beat, fold, off ? haste : -haste, 1],
      self: [0, ask, start, 1.25],
    })),
  )
  for (const [i, { spot, pose }] of spots.entries()) {
    const body = new Vector3(...bodies[i].at)
    expect(body.distanceTo(spot)).toBeGreaterThan(0.01)
    expect(body.distanceTo(bend(spot.clone(), pose, 1.25))).toBeLessThan(0.0005)
  }
})

// Breaks: leave the widening out, or the fainter light.
test('a thin limb far away is as wide as a dot, and as much fainter', async ({ company, page }) => {
  await company.open()
  // A point on top of a tube through the middle; its last number is how thick the tube is.
  const tube = (thick: number) => ({ ...STILL, position: [0, thick, 0], limb: [0, 0, 0, thick] })
  const [thin, thick] = await moved(page, 50, [tube(0.004), tube(0.05)])
  expect(thin.at[1] * 50).toBeCloseTo(0.87)
  expect(thin.near).toBeCloseTo((0.004 * 50) / 0.87)
  expect(thick.at[1]).toBeCloseTo(0.05)
  expect(thick.near).toBe(1)
})

/** How red and how blue the middle of the sun is, each against the third colour. */
async function hue(page: Page) {
  // Its words stand below it, above it or at a side, as there is room: it is the brightest of the four places.
  const { x, y, width, height } = (await page.locator('.space-sun').boundingBox())!
  const [side, off] = [8, 19]
  const from = { x: x - off - side, y: y - off - side }
  const [w, h] = [width + 2 * (off + side), height + 2 * (off + side)]
  // One pixel for each point, also where the window has more.
  const picture = await page.screenshot({ clip: { ...from, width: w, height: h }, scale: 'css' })
  const places = [[w / 2, side], [w / 2, h - side], [side, h / 2], [w - side, h / 2]].map(([x, y]) => [x! - side / 2, y! - side / 2])
  return page.evaluate(async ({ from, places, side }) => {
    const image = await createImageBitmap(new Blob([Uint8Array.from(atob(from), (one) => one.charCodeAt(0))]))
    const canvas = new OffscreenCanvas(image.width, image.height)
    const paper = canvas.getContext('2d')!
    paper.drawImage(image, 0, 0)
    const means = places.map(([x, y]) => {
      const { data } = paper.getImageData(x!, y!, side, side)
      return [0, 1, 2].map((at) => data.reduce((sum, one, i) => (i % 4 === at ? sum + one : sum), 0) / (data.length / 4))
    })
    const light = (mean: number[]) => mean[0]! + mean[1]! + mean[2]!
    const [red, third, blue] = means.toSorted((a, b) => light(b) - light(a))[0]!
    return { red: red! / third!, blue: blue! / third!, light: red! + third! + blue! }
  }, { from: picture.toString('base64'), places, side })
}

for (const { kept, gold } of [
  { kept: { sky: 'amber', sun: 'gold' }, gold: true },
  { kept: { sun: 'no such sun' }, gold: false },
]) {
  test(`the sun for a kept ${kept.sun} is ${gold ? 'gold' : 'the usual blue'}`, async ({ company, page }) => {
    await page.addInitScript((colours) => localStorage.setItem('space-colours', JSON.stringify(colours)), kept)
    await company.open()
    await enter(page, true)
    await expect.poll(async () => {
      const { red, blue, light } = await hue(page)
      // The sky is far darker.
      return light > 300 && (gold ? red > 1.1 && blue < 1 : blue > 1.1 && red < 1)
    }).toBe(true)
  })
}

// Breaks: have `passes()` in tint.js make new uniforms in place of the old: the shaders keep the old ones. Leave out the
// line on `:popover-open` in hands.js: in Safari the panel stays.
test('a press in the look changes the sun at once, and the choice stays', async ({ company, page }, info) => {
  await company.open()
  await enter(page, true)
  await page.getByRole('button', { name: 'Look', exact: true }).click()
  const suns = page.getByRole('group', { name: 'Sun' })
  await expect(suns.getByRole('button', { name: 'Blue' })).toHaveAttribute('aria-pressed', 'true')
  await suns.getByRole('button', { name: 'Gold' }).click()
  await page.screenshot({ path: info.outputPath('look.png') })
  await page.keyboard.press('Escape')
  await expect(suns).toBeHidden()
  await expect.poll(async () => {
    const { red, blue, light } = await hue(page)
    return light > 300 && red > 1.1 && blue < 1
  }).toBe(true)
  await page.reload()
  await page.getByRole('button', { name: 'Look', exact: true }).click()
  await expect(suns.getByRole('button', { name: 'Gold' })).toHaveAttribute('aria-pressed', 'true')
})

// Breaks: leave `now.self` out of `step()` in chooser.js, or `still`; or call `changed()` there each time: an open page
// that nobody looks at then never comes to rest.
test('colours change by themselves only once asked, and never where less motion is wanted', async ({ company, page }) => {
  await company.open()
  const kept = await page.evaluate(async () => {
    const file = '/space/look/chooser.js'
    const { chooser }: typeof import('../space/look/chooser.js') = await import(file)
    const bar = document.body.appendChild(document.createElement('div'))
    let touches = 0
    const one = chooser(bar, () => touches++)
    const now = () => {
      const { sky, sun } = JSON.parse(localStorage.getItem('space-colours') ?? '{"sky":"blue","sun":"blue"}')
      return `${sky} ${sun}`
    }
    one.step(500, false)
    const unasked = now()
    ;[...document.querySelectorAll('button')].find((button) => button.textContent === 'Change by itself')!.click()
    one.step(500, true)
    const calm = now()
    one.step(1, false)
    return { unasked, calm, asked: now(), touches }
  })
  expect(kept).toMatchObject({ unasked: 'blue blue', calm: 'blue blue', touches: 0 })
  expect(kept.asked).not.toContain('blue')
})

// Break: leave `pass?.to(1)` out of `close()` in chooser.js: the light stops half way.
test('a space closed while its colours change keeps the ones chosen', async ({ company, page }) => {
  await company.open()
  const { closed, chosen } = await page.evaluate(async () => {
    const files = ['chooser', 'tint', 'colours'].map((name) => import(`/space/look/${name}.js`))
    const [{ chooser }, { tint }, { SUNS }] = await Promise.all(files)
    const one = chooser(document.body.appendChild(document.createElement('div')), () => {})
    document.querySelector<HTMLElement>('[aria-label=Sun] button:nth-of-type(2)')!.click()
    one.step(0.4, false)
    one.close()
    const { sun } = JSON.parse(localStorage.getItem('space-colours')!)
    return { closed: tint.light.value.toArray() as number[], chosen: SUNS[sun].light as number[] }
  })
  chosen.forEach((part, i) => expect(closed[i]).toBeCloseTo(part))
})

// Break: give the bar's notes in space.css `flex: 0 1 auto`: with wider letters they take a row of their own.
test('the bar with the look in it stays one row, with wider letters too', async ({ company, page }) => {
  await company.open()
  await enter(page)
  await expect(page.locator('#read')).toContainText('Read at')
  const look = page.getByRole('button', { name: 'Look', exact: true })
  for (const letters of ['0', '0.06em', '0.12em']) {
    await page.evaluate((letters) => {
      const wider = new CSSStyleSheet()
      wider.replaceSync(`body, button { letter-spacing: ${letters} !important }`)
      document.adoptedStyleSheets = [wider]
    }, letters)
    const bar = (await page.locator('#rest').boundingBox())!
    expect(bar.height).toBeLessThan((await look.boundingBox())!.height * 1.5)
    expect(bar.x + bar.width).toBeLessThanOrEqual(900)
    // Every button is whole; only the words beside them give way.
    for (const button of await page.locator('#rest button:visible').all())
      expect(await button.evaluate((one) => one.scrollWidth - one.clientWidth)).toBeLessThanOrEqual(0)
  }
})

// Breaks, each in turn, in space.css: give the bar `flex-wrap: nowrap`; or its parts `flex: none`, and what stands in one
// of them takes no second row; or cut the unread tasks as the time is.
for (const [state, stopped] of [['goes on', null], ['stands still', '2026-05-04T09:50:00Z']] as const)
  test(`while all work ${state}, every button of the bar can be pressed`, async ({ company, page }) => {
    company.answers['page.switches'] = { stopped, quiet: null }
    await page.addInitScript(() => localStorage.setItem('beside', JSON.stringify({ side: 'right', share: 0.7 })))
    await company.open()
    await enter(page)
    await expect(page.locator('#say').getByRole('button', { name: stopped ? 'Let all work go on' : 'Stop all work' })).toBeVisible()
    const whole = async (width: number, room: number) => {
      for (const letters of ['0', '0.2em', '0.35em']) {
        await page.evaluate((letters) => {
          const wider = new CSSStyleSheet()
          wider.replaceSync(`body, button { letter-spacing: ${letters} !important }`)
          document.adoptedStyleSheets = [wider]
        }, letters)
        for (const button of await page.locator('#rest button:visible').all()) {
          const box = (await button.boundingBox())!
          expect(box.x + box.width, `${await button.textContent()} at ${width} px, ${letters}`).toBeLessThanOrEqual(room)
        }
        // What the page is missing stands there whole; beside a card there is no room for words.
        const note = page.locator('#unread')
        if (await note.isVisible()) {
          const cut = await note.evaluate((it) => [it.scrollWidth - it.clientWidth, it.scrollHeight - it.clientHeight, it.getBoundingClientRect().right])
          expect(Math.max(cut[0], cut[1]), `the note is cut at ${width} px, ${letters}`).toBeLessThanOrEqual(0)
          expect(cut[2], `the note at ${width} px, ${letters}`).toBeLessThanOrEqual(room)
        }
      }
    }
    for (const width of [1280, 1024, 900, 768, 620]) {
      await page.setViewportSize({ width, height: 600 })
      await whole(width, width)
    }
    // Beside a card at its widest, the bar has what the card leaves.
    await page.setViewportSize({ width: 960, height: 600 })
    await title(page, 'T-0003').click()
    await expect(page.locator('dialog.card')).toBeVisible()
    await whole(960, 288)
  })

// Break: leave out the listener for a click on `opener` in chooser.js: the menu stays over the space.
test('in a narrow window the look leaves two thirds of the space to see', async ({ company, page }, info) => {
  await page.setViewportSize({ width: 390, height: 700 })
  await company.open()
  await page.locator('#more').click()
  await page.getByRole('button', { name: 'In 3D' }).click()
  await page.getByRole('button', { name: 'Look', exact: true }).click()
  await expect(page.getByRole('button', { name: 'Whole space' })).toBeHidden()
  for (const name of ['Emerald', 'Jade', 'Change by itself']) await expect(page.getByRole('button', { name })).toBeInViewport({ ratio: 1 })
  expect((await page.locator('.space-look').boundingBox())!.height).toBeLessThan(700 / 3)
  await page.getByRole('button', { name: 'Emerald' }).click()
  await page.screenshot({ path: info.outputPath('phone.png') })
})

test('the words are read over the brightest cloud', async ({ company, page }) => {
  await company.open()
  await enter(page)
  await page.keyboard.press('d')
  const faint = await page.evaluate(() => {
    const cloud = [134, 217, 202]
    const parts = (colour: string) => (colour.match(/[\d.]+/g) ?? []).map(Number)
    const light = (colour: number[]) => {
      const [r, g, b] = colour.map((one) => (one / 255 <= 0.04045 ? one / 255 / 12.92 : ((one / 255 + 0.055) / 1.055) ** 2.4))
      return 0.2126 * r! + 0.7152 * g! + 0.0722 * b! + 0.05
    }
    const words = document.querySelectorAll('.space-title :is(strong, span, em, b), .space-name, .space-arrow')
    return [...words].flatMap((one) => {
      const under = one.matches('.space-arrow') ? getComputedStyle(one, '::before') : getComputedStyle(one.closest('.space-title, .space-name')!)
      const [r = 0, g = 0, b = 0, much = 1] = parts(under.backgroundColor)
      const ground = [r, g, b].map((one, i) => one * much + cloud[i]! * (1 - much))
      const { color, fontSize } = getComputedStyle(one)
      const apart = light(parts(color)) / light(ground)
      // Large signs are read at less.
      return apart < (parseFloat(fontSize) >= 24 ? 3 : 4.5) ? [`${one.textContent} ${apart.toFixed(2)}`] : []
    })
  })
  expect(faint).toEqual([])
})

/** Takes a member in the hand: they move, so where one was a moment ago nobody may be. */
async function take(page: Page) {
  const sky = page.locator('.space-sky')
  await expect(async () => {
    // One before no words: a press there goes to them.
    const box = await page.locator('.space-sign').evaluateAll((all) =>
      all.map((sign) => sign.getBoundingClientRect().toJSON() as DOMRect).find(({ x, y, width, height }) => !document.elementFromPoint(x + width / 2, y + height / 2)?.closest('a, button'))!)
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2)
    await soon(sky).toHaveClass(/space-take/, { timeout: 200 })
    await soon(page.locator('.space-carry')).toBeVisible({ timeout: 200 })
    await page.mouse.down()
    await page.mouse.move(box.x + 30, box.y + 30, { steps: 3 })
    const held = await page.locator('.space-carry').filter({ hasText: 'let go on a task' }).isVisible()
    if (!held) await page.mouse.up()
    await soon(page.locator('.space-carry')).toContainText('let go on a task', { timeout: 200 })
  }).toPass()
}

/** What a finger does: it comes down on a member's sign, goes over to a planet, lifts. */
const finger = (page: Page, way: 'at once' | 'rests' | 'rests by a planet' | 'rests before a planet' | 'goes over' | 'lifts' | 'is lost' | 'gets a second') =>
  page.evaluate(([way, over]) => {
    const sky = document.querySelector<HTMLElement>('.space-sky')!
    // No browser captures a finger that a script made.
    sky.setPointerCapture = () => {}
    const middle = (element: Element) => {
      const { x, y, width, height } = element.getBoundingClientRect()
      return { clientX: x + width / 2, clientY: y + height / 2 }
    }
    const send = (type: string, at: { clientX: number, clientY: number }, pointerId = 7) =>
      sky.dispatchEvent(new PointerEvent(type, { bubbles: true, pointerId, pointerType: 'touch', ...at }))
    const to = middle(document.querySelector('.space-title[data-task="T-0004"]')!)
    const away = (at: typeof to) => Math.hypot(at.clientX - to.clientX, at.clientY - to.clientY)
    // The longest way turns the view the most.
    const [from] = [...document.querySelectorAll('.space-sign:not(.space-unseen)')].map(middle).sort((a, b) => away(b) - away(a))
    if (way === 'rests by a planet') {
      const signs = [...document.querySelectorAll('.space-sign:not(.space-unseen)')].map(middle)
      const near = [...document.querySelectorAll('.space-title[data-task]:not(.space-unseen)')].flatMap((title) => {
        const { left, right, top, bottom } = title.getBoundingClientRect()
        return signs.map(({ clientX: x, clientY: y }) => {
          const at = { clientX: Math.min(Math.max(x, left + 1), right - 1), clientY: Math.min(Math.max(y, top + 1), bottom - 1) }
          return { at, far: Math.hypot(at.clientX - x, at.clientY - y) }
        })
      })
      send('pointerdown', near.sort((a, b) => a.far - b.far)[0].at)
      return
    }
    if (way === 'rests before a planet') {
      const { left, right, top, bottom, x, y, width, height } = document.querySelector('.space-title[data-task="T-0001"]')!.getBoundingClientRect()
      const [cx, cy] = [x + width / 2, y + height / 2]
      // Its words stand on any side of it.
      const mouse = (type: string, { x, y }: { x: number, y: number }) =>
        sky.dispatchEvent(new PointerEvent(type, { bubbles: true, pointerId: 1, pointerType: 'mouse', clientX: x, clientY: y }))
      const planet = [{ x: cx, y: top - over }, { x: cx, y: bottom + over }, { x: left - over, y: cy }, { x: right + over, y: cy }].find((at) => {
        mouse('pointermove', at)
        return sky.classList.contains('space-over')
      }) ?? { x: cx, y: top - over }
      mouse('pointerleave', planet)
      const [near] = [...document.querySelectorAll('.space-sign')].map(middle)
        .map(({ clientX, clientY }) => ({ x: clientX - planet.x, y: clientY - planet.y }))
        .sort((a, b) => Math.hypot(a.x, a.y) - Math.hypot(b.x, b.y))
      const share = Math.min(1, 18 / Math.hypot(near.x, near.y))
      return send('pointerdown', { clientX: planet.x + near.x * share, clientY: planet.y + near.y * share })
    }
    if (way === 'lifts') return send('pointerup', from)
    if (way === 'is lost') return send('pointercancel', from)
    if (way === 'gets a second') {
      send('pointerdown', from, 8)
      send('pointerup', from, 8)
      return send('pointerup', to)
    }
    if (way !== 'goes over') send('pointerdown', from)
    if (way === 'rests') return
    for (const part of [0.25, 0.5, 0.75, 1])
      send('pointermove', { clientX: from.clientX + (to.clientX - from.clientX) * part, clientY: from.clientY + (to.clientY - from.clientY) * part })
    if (way === 'at once') send('pointerup', to)
  }, [way, OVER] as const)

/** Until a member lies in the finger: they move, so where one was a moment ago nobody may be. */
const rests = (page: Page, way: 'rests' | 'rests by a planet' | 'rests before a planet') =>
  expect(async () => {
    await finger(page, 'is lost')
    await finger(page, way)
    await expect(page.locator('.space-carry').filter({ hasText: 'let go on a task' })).toBeVisible({ timeout: 1000 })
  }).toPass()

// Breaks: take a member as the finger comes down; let a finger that rests take none; mean a planet before it is pulled; put the member there
// as the touch is cancelled, or as a second finger comes.
test('a finger takes a member once it rested there, and turns the view when it moves at once', async ({ company, page }) => {
  company.press = (sent) => {
    if (sent.send === 'ask') return { ask: { sentence: 'dev-2 for Oven', mark: 'c4' } }
    if (sent.send === 'word') return { said: { id: 'W-0001', sentence: 'dev-2 for Oven', undoable: false } }
  }
  await company.open()
  await enter(page)
  const carry = page.locator('.space-carry')
  const at = () => middle(page, '.space-title[data-task="T-0004"]')
  const before = await at()
  await finger(page, 'at once')
  await expect.poll(async () => Math.hypot((await at()).x - before.x, (await at()).y - before.y)).toBeGreaterThan(20)
  await expect(carry).toBeHidden()
  expect(company.sent).toEqual([])

  await rests(page, 'rests by a planet')
  await expect(carry).toContainText('let go on a task')
  for (const end of ['is lost', 'gets a second', 'lifts'] as const) {
    await rests(page, 'rests')
    await finger(page, 'goes over')
    await expect(carry).toHaveText(/^Put .* on /)
    expect(company.sent).toEqual([])
    await finger(page, end)
    await expect(carry).toBeHidden()
  }
  await expect(page.locator('dialog.say')).toContainText('Written down as W-0001.')
  const words = company.sent.flatMap((sent) => (sent.send === 'word' ? [sent.word] : []))
  expect(words).toEqual([{ says: 'assign', member: expect.any(String), task: 'T-0004' }])
})

// Break: let a finger that took a member press nothing as it lifts.
test('a slow tap on a planet opens its task, though a member flies before it', async ({ company, page }) => {
  // Few enough parts for a planet: a press on a star flies into it.
  company.answers['page.tasks']!.tasks[0].filled = { done: 6, all: 8 }
  await company.open()
  await enter(page)
  await expect(async () => {
    await rests(page, 'rests before a planet')
    await finger(page, 'lifts')
    await expect(page.getByRole('dialog', { name: 'Garden shop' })).toBeVisible({ timeout: 1000 })
  }).toPass()
  expect(company.sent).toEqual([])
})

// Breaks: ask who is under the mouse only as it moves; go on asking while a button turns the view; or offer one that flies before words.
test('the name under the mouse goes once its member does, or the view turns', async ({ company, page }) => {
  await company.open()
  await enter(page)
  const [sky, carry] = [page.locator('.space-sky'), page.locator('.space-carry')]
  const over = () =>
    expect(async () => {
      const box = (await page.locator('.space-sign').first().boundingBox())!
      await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2)
      await soon(carry).toBeVisible({ timeout: 200 })
    }).toPass()
  await over()
  await page.keyboard.down('ArrowRight')
  await expect(carry).toBeHidden()
  await expect(sky).not.toHaveClass(/space-take/)
  await page.keyboard.up('ArrowRight')

  await over()
  const box = (await page.locator('.space-sign').first().boundingBox())!
  await page.mouse.down({ button: 'right' })
  await page.mouse.move(box.x + 25, box.y + 25, { steps: 3 })
  await expect(carry).toBeHidden()
  await page.mouse.up({ button: 'right' })

  // A press on words goes to them, so nobody is offered there.
  await over()
  const { x, y } = (await page.locator('.space-sign').first().boundingBox())!
  await page.locator('.space-sun').dispatchEvent('pointermove', { bubbles: true, pointerType: 'mouse', clientX: x + 8, clientY: y + 8 })
  expect(await carry.isVisible()).toBe(false)
})

// Break: send no word as the hand lets go, or send it wherever it does.
test('a member pulled onto a task is put on it, and let go elsewhere it is not', async ({ company, page }, info) => {
  company.press = (sent) => {
    if (sent.send === 'ask') return { ask: { sentence: 'dev-2 for Oven', mark: 'c4' } }
    if (sent.send === 'word') return { said: { id: 'W-0001', sentence: 'dev-2 for Oven', undoable: false } }
  }
  await company.open()
  await enter(page)
  const carry = page.locator('.space-carry')
  await take(page)
  await page.mouse.up()
  await expect(carry).toBeHidden()
  await take(page)
  await page.keyboard.press('Escape')
  await expect(carry).toBeHidden()
  await page.mouse.up()
  expect(company.sent).toEqual([])

  await take(page)
  const at = await middle(page, '.space-title[data-task="T-0004"]')
  await page.mouse.move(at.x, at.y, { steps: 5 })
  await expect(carry).toHaveText(/^Put .* on /)
  await page.screenshot({ path: info.outputPath('carried.png') })
  await page.mouse.up()
  await expect(page.locator('dialog.say')).toContainText('Written down as W-0001.')
  const words = company.sent.flatMap((sent) => (sent.send === 'word' ? [sent.word] : []))
  expect(words).toEqual([{ says: 'assign', member: expect.any(String), task: 'T-0004' }])
})

type Point = { x: number, y: number }

/** The middle of each thing that the mouse can mean. */
const things = (page: Page) =>
  page.evaluate(async () => {
    // On a slow machine two looks may else fall between two pictures.
    for (let i = 0; i < 3; i++) await new Promise(requestAnimationFrame)
    const sky = document.querySelector<HTMLElement>('.space-sky')!
    const { width, height } = sky.getBoundingClientRect()
    const near: { x: number, y: number }[][] = []
    for (let y = 70; y < height; y += 6)
      for (let x = 0; x < width; x += 6) {
        sky.dispatchEvent(new PointerEvent('pointermove', { bubbles: true, pointerId: 1, pointerType: 'mouse', clientX: x, clientY: y }))
        if (!sky.classList.contains('space-over')) continue
        const own = near.find((points) => points.some((one) => Math.hypot(one.x - x, one.y - y) < 9))
        if (own) own.push({ x, y })
        else near.push([{ x, y }])
      }
    const mean = (all: number[]) => all.reduce((sum, one) => sum + one, 0) / all.length
    return near.map((points) => ({ x: mean(points.map(({ x }) => x)), y: mean(points.map(({ y }) => y)) }))
  })

/** The same once all of them stand still: a planet that was pulled springs back. */
async function rested(page: Page) {
  let all = await things(page)
  await expect.poll(async () => {
    const before = JSON.stringify(all)
    all = await things(page)
    return JSON.stringify(all) === before
  }, { intervals: [300] }).toBe(true)
  return all
}

/** The middle of the planet that has this name. */
async function planet(page: Page, name: string) {
  const mouse = hand(page, 'mouse')
  for (let i = 0; i < 6; i++) {
    const all = await rested(page)
    const words = (await page.locator('.space-title', { hasText: name }).boundingBox())!
    const away = ({ x, y }: Point) => Math.hypot(Math.max(words.x - x, x - words.x - words.width, 0), Math.max(words.y - y, y - words.y - words.height, 0))
    const at = all.sort((a, b) => away(a) - away(b))[i]
    if (!at) break
    await mouse.down(at)
    await mouse.move({ x: at.x + 90, y: at.y })
    const found = await page.locator('.space-carry').filter({ hasText: name }).isVisible()
    await page.keyboard.press('Escape')
    await mouse.up(at)
    // A pull at the sun has shifted the view.
    await page.locator('.space-sky').focus()
    await page.keyboard.press('Home')
    await rested(page)
    if (found) return at
  }
  throw new Error(`no planet is named ${name}`)
}

/** A mouse or a finger on the sky, which no browser captures where a script made it. */
const hand = (page: Page, pointerType: 'mouse' | 'touch') => {
  const send = (type: string, at: Point, pointerId = 7) =>
    page.evaluate(([type, at, pointerId, pointerType]) => {
      const sky = document.querySelector<HTMLElement>('.space-sky')!
      sky.setPointerCapture = () => {}
      sky.dispatchEvent(new PointerEvent(type, { bubbles: true, pointerId, pointerType, clientX: at.x, clientY: at.y }))
    }, [type, at, pointerId, pointerType] as const)
  return {
    down: (at: Point, id?: number) => send('pointerdown', at, id),
    move: (at: Point) => send('pointermove', at),
    up: (at: Point, id?: number) => send('pointerup', at, id),
    lost: (at: Point) => send('pointercancel', at),
  }
}

/** Pulls away from the sun, or toward it, until the line says this. */
async function until(page: Page, hold: ReturnType<typeof hand>, from: Point, says: string, way: 1 | -1 = 1) {
  const { width, height } = page.viewportSize()!
  const out = { x: from.x - width / 2, y: from.y - height / 2 }
  const long = Math.hypot(out.x, out.y)
  const line = page.locator('.space-carry')
  for (let far = 10; far < 700; far += 10) {
    const at = { x: from.x + (out.x / long) * far * way, y: from.y + (out.y / long) * far * way }
    await hold.move(at)
    if ((await line.isVisible()) && (await line.textContent()) === says) return at
  }
  throw new Error(`the line never said "${says}"`)
}

/** Opens the space with planets that stand still. */
async function still(company: Company, page: Page) {
  company.press = (sent) => {
    if (sent.send === 'ask') return { ask: { sentence: 'Garden shop to Next', mark: 'c4' } }
    if (sent.send === 'word') return { said: { id: 'W-0001', sentence: 'Garden shop to Next', undoable: true } }
  }
  await page.emulateMedia({ reducedMotion: 'reduce' })
  await company.open()
  await company.unfold()
  await page.evaluate(drawNothing)
  await page.getByRole('button', { name: 'In 3D' }).click()
  await expect(page.locator('.space-sky canvas')).toBeVisible()
  // The menu of a narrow window lies over the space until then.
  await page.keyboard.press('Escape')
  await expect(seen(page, 'T-0001')).toBeVisible()
}

const written = (company: Company) => company.sent.flatMap((sent) => (sent.send === 'word' ? [sent.word] : []))

// Breaks, each alone: let a planet come along at the first move; or put the light under the canvas.
test('a planet pulled onto another orbit is moved there, and one that is only nudged stays', async ({ company, page }) => {
  await still(company, page)
  const [line, lit] = [page.locator('.space-carry'), page.locator('canvas ~ .space-lit:has(~ .space-titles) path[d]')]
  const mouse = hand(page, 'mouse')
  const from = await planet(page, 'Garden shop')
  await mouse.down(from)
  await mouse.move({ x: from.x + 20, y: from.y + 20 })
  await expect(line).toBeHidden()
  await mouse.up({ x: from.x + 20, y: from.y + 20 })
  expect(company.sent).toEqual([])
  await expect(page.locator('dialog.card')).toBeHidden()

  const start = await planet(page, 'Garden shop')
  await mouse.down(start)
  const at = await until(page, mouse, start, 'Move Garden shop to Next')
  await expect(lit).toHaveCount(1)
  await expect(title(page, 'T-0001')).toHaveCSS('opacity', '0')
  // The line may lie clear of its mark, which goes all the same.
  const marks = page.locator('.space-mark.space-covered')
  await expect(marks).toHaveCount(1)
  expect(company.sent).toEqual([])
  await mouse.up(at)
  await expect(page.locator('dialog.say')).toContainText('Written down as W-0001.')
  expect(written(company)).toEqual([{ says: 'orbit', task: 'T-0001', to: 'next' }])
  await expect(line).toBeHidden()
  await expect(lit).toHaveCount(0)
  await expect(title(page, 'T-0001')).toHaveCSS('opacity', '1')
  await expect(marks).toHaveCount(0)
})

// Breaks, each alone: send its own orbit too; take the last orbit for a place far outside; or let Escape end the hold as letting go does.
test('a planet let go on its own orbit, outside every orbit or after Escape stays', async ({ company, page }) => {
  await still(company, page)
  const mouse = hand(page, 'mouse')
  const line = page.locator('.space-carry')
  for (const [name, says, way] of [
    ['Garden shop', 'Garden shop stays on Now', -1],
    ['Garden shop', 'Garden shop: let go on an orbit', 1],
    ['Old maps', 'Old maps: let go on an orbit', 1],
  ] as const) {
    const from = await planet(page, name)
    await mouse.down(from)
    await mouse.up(await until(page, mouse, from, says, way))
    await expect(line).toBeHidden()
  }
  const from = await planet(page, 'Garden shop')
  await mouse.down(from)
  const at = await until(page, mouse, from, 'Move Garden shop to Later')
  await page.keyboard.press('Escape')
  await expect(line).toBeHidden()
  await mouse.up(at)
  expect(company.sent).toEqual([])
  await expect(page.locator('dialog.say')).toBeHidden()
})

// Breaks, each alone: take a planet for a finger that does not rest; send as the touch is cancelled or a second finger comes; or let the line
// lie on the number at the sun.
test('on a phone a finger that rests on a planet pulls it, and the line keeps off the number at the sun', async ({ company, page }) => {
  await page.setViewportSize({ width: 390, height: 760 })
  await still(company, page)
  const finger = hand(page, 'touch')
  const line = page.locator('.space-carry')
  for (const end of ['lost', 'second', 'up'] as const) {
    const from = await planet(page, 'Garden shop')
    await finger.down(from)
    await expect(line).toHaveText('Garden shop: pull it to an orbit')
    const at = await until(page, finger, from, 'Move Garden shop to Next')
    expect(await page.evaluate(() => {
      const [a, b] = ['.space-carry', '.space-sun'].map((one) => document.querySelector(one)!.getBoundingClientRect())
      return a!.left < b!.right && a!.right > b!.left && a!.top < b!.bottom && a!.bottom > b!.top
    })).toBe(false)
    expect(company.sent).toEqual([])
    if (end === 'second') {
      await finger.down({ x: 40, y: 300 }, 8)
      await finger.up({ x: 40, y: 300 }, 8)
    }
    await finger[end === 'lost' ? 'lost' : 'up'](at)
    await expect(line).toBeHidden()
  }
  await expect(page.locator('dialog.say')).toContainText('Written down as W-0001.')
  expect(written(company)).toEqual([{ says: 'orbit', task: 'T-0001', to: 'next' }])
})

test('on a phone a finger that moves at once from a planet turns the view', async ({ company, page }) => {
  await still(company, page)
  const from = await planet(page, 'Garden shop')
  const finger = hand(page, 'touch')
  const before = await middle(page, '.space-title[data-task="T-0004"]')
  await finger.down(from)
  for (const far of [20, 60, 120, 200]) await finger.move({ x: from.x + far, y: from.y })
  await finger.up({ x: from.x + 200, y: from.y })
  await expect.poll(async () => Math.abs((await middle(page, '.space-title[data-task="T-0004"]')).x - before.x)).toBeGreaterThan(20)
  await expect(page.locator('.space-carry')).toBeHidden()
  expect(company.sent).toEqual([])
})

// Break: count an open menu in `edges` of space.js: the sun stands under the menu.
for (const [press, how] of [['In 3D', 'the space opens'], ['Whole space', 'the whole space comes back']]) {
  test(`on a phone ${how} in the middle, though the menu it was asked from lies over it`, async ({ company, page }) => {
    await page.setViewportSize({ width: 390, height: 760 })
    await company.open()
    await company.unfold()
    await page.getByRole('button', { name: 'In 3D' }).click()
    const words = page.locator('.space-sun:not(.space-unseen)')
    const high = async () => (await words.boundingBox())?.y ?? 0
    // The menu is still open while the space is set.
    await expect.poll(high, { message: 'the words at the sun, from the top' }).toBeGreaterThan(250)
    if (press === 'Whole space') await page.getByRole('button', { name: press }).click()
    await expect(page.locator('#rest')).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(page.locator('#rest')).toBeHidden()
    expect(await high()).toBeLessThan(480)
  })
}
