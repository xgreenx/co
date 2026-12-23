// The space in 3D. A picture is drawn by the processor here, so it is small and nothing asks how fast it is.

import type { Page } from '@playwright/test'
import { expect, test } from './open.js'

test.use({ viewport: { width: 900, height: 600 } })

const title = (page: Page, id: string) => page.locator(`.space-title[data-task="${id}"]`)
const seen = (page: Page, id: string) => page.locator(`.space-title[data-task="${id}"]:not(.space-unseen)`)

async function middle(page: Page, selector: string) {
  const box = (await page.locator(selector).boundingBox())!
  return { x: box.x + box.width / 2, y: box.y + box.height / 2 }
}

async function enter(page: Page) {
  await page.getByRole('button', { name: 'In 3D' }).click()
  await expect(page.locator('.space-sky canvas')).toBeVisible()
  await expect(seen(page, 'T-0001')).toBeVisible()
}

test('the space shows every task and counts what waits', async ({ company, page }, info) => {
  await company.open()
  await enter(page)
  await expect(page.locator('.space-sun')).toHaveText('5wait on you')
  for (const id of ['T-0001', 'T-0002', 'T-0003', 'T-0004', 'T-0005']) await expect(seen(page, id)).toBeVisible()
  await expect(title(page, 'T-0001')).toHaveText(/Garden shop72%/)
  await expect(page.locator('.space-arrow:visible')).toHaveCount(0)
  await page.screenshot({ path: info.outputPath('space.png') })
})

test('a press flies to a planet, a second one opens its task', async ({ company, page }, info) => {
  await company.open()
  await enter(page)
  const words = await middle(page, '.space-title[data-task="T-0001"]')
  const box = (await title(page, 'T-0001').boundingBox())!
  await page.mouse.click(words.x, box.y - 12)
  // Close by, its name stays; the others and the sun lie outside, each with its arrow.
  await expect(page.locator('.space-arrow:visible')).toHaveCount(5)
  await expect(seen(page, 'T-0001')).toBeVisible()
  await expect(page.getByRole('dialog')).toBeHidden()
  const sky = await middle(page, '.space-sky')
  await expect
    .poll(async () => {
      await page.mouse.click(sky.x, sky.y)
      return page.getByRole('dialog', { name: 'Garden shop' }).isVisible()
    })
    .toBe(true)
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

test('no program is new to the browser at the first way to a planet', async ({ company, page }) => {
  await page.addInitScript(() => {
    const used = new Set<WebGLProgram>()
    const use = WebGL2RenderingContext.prototype.useProgram
    WebGL2RenderingContext.prototype.useProgram = function (program) {
      if (program) used.add(program)
      use.call(this, program)
    }
    Object.assign(window, { programs: () => used.size })
  })
  const programs = () => page.evaluate(() => (window as unknown as { programs(): number }).programs())
  await company.open()
  await enter(page)
  await expect.poll(programs).toBeGreaterThan(1)
  const before = await programs()
  const words = await middle(page, '.space-title[data-task="T-0001"]')
  await page.mouse.click(words.x, (await title(page, 'T-0001').boundingBox())!.y - 12)
  await expect(page.locator('.space-arrow:visible')).toHaveCount(5)
  expect(await programs()).toBe(before)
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

test('the keyboard reaches every task and opens it', async ({ company, page }) => {
  await company.open()
  await enter(page)
  await title(page, 'T-0004').focus()
  await page.keyboard.press('Tab')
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
    const shape = space(place, () => {}, () => {}, { ...plain, planet })
    const after: number[] = []
    for (const answer of [tasks, tasks, undefined, tasks]) {
      shape.update({ tasks: answer })
      await new Promise((done) => setTimeout(done))
      after.push(count)
    }
    shape.close()
    return after
  }, company.answers['page.tasks'])
  expect(painted).toEqual([5, 5, 5, 10])
})

test('what happened to the tasks is read in 3D alone, and only as it moved', async ({ company, page }) => {
  await company.open()
  await expect(page.locator('#read')).toContainText('Read at')
  expect(company.reads()).not.toContain('page.day')
  await enter(page)
  await expect.poll(() => company.reads()).toEqual(['page.day'])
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
    const V = { eye: { near: 0.1 }, size: { w: 900, h: 900 }, seen: () => ({ x: 450, y: 450, deep: 50, unit: 20 }) }
    const at = { x: 0, y: 0, z: 0 }
    const [title] = named(document.body)([{ name: 'dev-1', at, reach: 3 }], V as never)
    return title!.spots.find(({ up }) => up === 0)!.y
  })
  expect(below).toBeGreaterThanOrEqual(450 + 3 * 20)
})

test('a member has its name near by, and none from far', async ({ company, page }) => {
  await company.open()
  await enter(page)
  await expect(page.locator('.space-name')).toHaveCount(0)
  const words = await middle(page, '.space-title[data-task="T-0001"]')
  await page.mouse.move(words.x, words.y)
  const name = page.locator('.space-name:not(.space-unseen)', { hasText: 'dev-1' })
  // Right at the planet a member may fly outside the window.
  for (let i = 0; i < 60 && !(await name.isVisible()); i++) await page.mouse.wheel(0, -60)
  await expect(name).toBeVisible()
})

test('a member flies to the task whose row it takes', async ({ company, page }) => {
  await company.open()
  const { 'page.tasks': tasks, 'page.members': members } = company.answers
  const states = await page.evaluate(async (parts) => {
    const files = ['/space/space.js', '/space/look/plain.js', '/three/three.js']
    const [{ space }, { plain }, { Group }] = await Promise.all(files.map((file) => import(file)))
    const seen = new Set<string>()
    const frame = (fliers: { name: string, state: string }[]) => {
      for (const { name, state } of fliers) if (name === 'dev-1') seen.add(state)
      return fliers.map(() => 0)
    }
    const flock = () => ({ object: new Group(), frame, close() {} })
    const place = document.body.appendChild(document.createElement('div'))
    place.style.cssText = 'position:fixed;inset:0'
    const shape = space(place, () => {}, () => {}, { ...plain, flock })
    const moves = { asks: [], messages: [], more: false }
    const day = (...events: object[]) => ({ day: { events, next: null, unread: 0 }, moves })
    shape.update(parts)
    shape.live(day())
    await new Promise((done) => setTimeout(done, 300))
    const before = [...seen]
    shape.live(day({ kind: 'taken', row: 'Scans', at: new Date().toISOString(), task: 'T-0004', by: 'dev-1' }))
    await new Promise((done) => setTimeout(done, 1000))
    shape.close()
    return [before, [...seen]]
  }, { tasks, members })
  expect(states).toEqual([['work'], ['work', 'way']])
})

test('the members start at their tasks also when their answer comes first', async ({ company, page }) => {
  await company.open()
  const { 'page.tasks': tasks, 'page.members': members } = company.answers
  const states = await page.evaluate(async ({ tasks, members }) => {
    const files = ['/space/space.js', '/space/look/plain.js', '/three/three.js']
    const [{ space }, { plain }, { Group }] = await Promise.all(files.map((file) => import(file)))
    const seen = new Set<string>()
    const flock = () => ({ object: new Group(), frame: (fliers: { state: string }[]) => fliers.map(({ state }) => (seen.add(state), 0)), close() {} })
    const place = document.body.appendChild(document.createElement('div'))
    place.style.cssText = 'position:fixed;inset:0'
    const shape = space(place, () => {}, () => {}, { ...plain, flock })
    shape.update({ members })
    await new Promise((done) => setTimeout(done, 300))
    shape.update({ members, tasks })
    await new Promise((done) => setTimeout(done, 1000))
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
  await enter(page)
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

// Break: change one number in the last lines of `BODY`, or in `bend`.
test('the lamps of a creature move as its body does', async ({ company, page }) => {
  await company.open()
  const apart = await page.evaluate(async () => {
    const load = <T>(path: string): Promise<T> => import(path)
    const { BODY } = await load<typeof import('../space/look/creatures/shaders.js')>('/space/look/creatures/shaders.js')
    const { bend } = await load<typeof import('../space/look/creatures/herd.js')>('/space/look/creatures/herd.js')
    const { Vector3 } = await load<typeof import('../three/three.js')>('/three/three.js')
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
    for (const [kind, text] of [
      [gl.VERTEX_SHADER, head + BODY],
      [gl.FRAGMENT_SHADER, paint],
    ] as const) {
      const shader = gl.createShader(kind)!
      gl.shaderSource(shader, text)
      gl.compileShader(shader)
      if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(shader)!)
      gl.attachShader(program, shader)
    }
    gl.transformFeedbackVaryings(program, ['gl_Position'], gl.SEPARATE_ATTRIBS)
    gl.linkProgram(program)
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(program)!)
    gl.useProgram(program)
    const same = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]
    for (const name of ['projectionMatrix', 'modelViewMatrix'])
      gl.uniformMatrix4fv(gl.getUniformLocation(program, name), false, same)
    gl.uniform1f(gl.getUniformLocation(program, 'tall'), 900)
    const give = (name: string, ...values: number[]) => {
      const at = gl.getAttribLocation(program, name)
      if (at >= 0) gl.vertexAttrib4f(at, values[0], values[1] ?? 0, values[2] ?? 0, values[3] ?? 1)
    }
    const matrix = gl.getAttribLocation(program, 'instanceMatrix')
    for (let i = 0; i < 4; i++) gl.vertexAttrib4fv(matrix + i, same.slice(i * 4, i * 4 + 4))
    const moved = gl.createBuffer()
    gl.bindBufferBase(gl.TRANSFORM_FEEDBACK_BUFFER, 0, moved)
    gl.bufferData(gl.TRANSFORM_FEEDBACK_BUFFER, 16, gl.STREAM_READ)
    let most = 0
    let least = Infinity
    for (const [x, y, z] of [
      [0.8, 0.1, -0.2],
      [-0.1, 0.3, 0.1],
      [-1.4, -0.2, 0.3],
    ])
      for (const pose of [
        { beat: 3, start: 0.6, fold: 0.2, haste: 0.4, ask: 1, off: true },
        { beat: 47, start: 0.1, fold: 0.9, haste: 0.7, ask: 0, off: false },
      ]) {
        give('position', x, y, z)
        give('live', pose.beat, pose.fold, pose.off ? pose.haste : -pose.haste, 1)
        give('self', 0, pose.ask, pose.start, 1.25)
        give('tissue', 0, 0, 0, 0)
        gl.beginTransformFeedback(gl.POINTS)
        gl.drawArrays(gl.POINTS, 0, 1)
        gl.endTransformFeedback()
        const told = new Float32Array(4)
        gl.getBufferSubData(gl.TRANSFORM_FEEDBACK_BUFFER, 0, told)
        const from = new Vector3(x, y, z)
        const [body, lamp] = [new Vector3(...told), bend(from.clone(), pose, 1.25)]
        most = Math.max(most, body.distanceTo(lamp))
        least = Math.min(least, body.distanceTo(from))
      }
    return { most, least }
  })
  expect(apart.least).toBeGreaterThan(0.01)
  expect(apart.most).toBeLessThan(0.0005)
})
