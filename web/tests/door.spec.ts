import { expect, test } from './open.js'

const CODE = { is: 'code', code: 'K7P4-Q2MX', pass: 'a'.repeat(64), until: '2099-05-04T10:00:00+00:00' } as const

// Break: ask for the code as the page loads, and a page that somebody only opened pushes a waiting browser out.
test('a code is asked for by a press, and stays the same after a reload', async ({ company, page }) => {
  const steps: string[] = []
  company.inside = false
  company.door = (step) => {
    steps.push(step)
    return step === 'knock' ? CODE : { is: 'waits', until: CODE.until }
  }
  await company.open()
  const ask = page.getByRole('button', { name: 'Ask for a code' })
  await expect(ask).toBeVisible()
  expect(steps).toEqual([])
  await ask.click()
  await expect(page.getByText(CODE.code)).toBeVisible()
  await page.reload()
  await expect(page.getByText(CODE.code)).toBeVisible()
  expect(steps.filter((step) => step === 'knock')).toHaveLength(1)
})

// Break: keep the pass of the code, and it lies in the browser beside the one that took its place.
test('the page opens by itself once the browser is let in, with the pass for presses alone', async ({ company, page }) => {
  let typed = false
  const passes = new Set<string | null>()
  company.inside = false
  company.door = (step, pass) => {
    if (step === 'knock') return CODE
    passes.add(pass)
    if (!typed) return { is: 'waits', until: CODE.until }
    company.inside = true
    return { is: 'in', name: 'Safari at home', press: 'b'.repeat(64) }
  }
  await company.open('/#waits')
  await page.getByRole('button', { name: 'Ask for a code' }).click()
  await expect(page.getByText(CODE.code)).toBeVisible()
  typed = true
  await expect(page.getByRole('navigation', { name: 'Views' })).toBeVisible()
  await expect(page).toHaveURL(/#waits$/)
  expect([...passes]).toEqual([CODE.pass])
  expect(await page.evaluate(() => [localStorage.getItem('press'), sessionStorage.length])).toEqual(['b'.repeat(64), 0])
})

// Break: go on asking with a code that has run out, and the page shows one that nobody can use.
test('a code that has run out goes, and another can be asked for', async ({ company, page }) => {
  company.inside = false
  company.door = (step) => (step === 'knock' ? CODE : { is: 'gone' })
  await company.open()
  await page.getByRole('button', { name: 'Ask for a code' }).click()
  await expect(page.getByRole('button', { name: 'Ask for another code' })).toBeVisible()
  await expect(page.getByText(CODE.code)).toHaveCount(0)
})

test('a browser that gets no code is told which do, and one without an answer can ask again', async ({ company, page }) => {
  company.inside = false
  await company.open()
  await page.getByRole('button', { name: 'Ask for a code' }).click()
  const again = page.getByRole('button', { name: 'Ask again' })
  await expect(again).toBeVisible()
  company.door = () => ({ is: 'driven' })
  await again.click()
  await expect(page.getByText('Open this page in Safari')).toBeVisible()
  await expect(page.getByRole('button')).toHaveCount(0)
})

// Break: leave the page as it stands, and a browser that was taken out goes on showing what it read.
test('a browser that is taken out sees the door at its next question', async ({ company, page }) => {
  await company.open()
  await expect(page.getByRole('navigation', { name: 'Views' })).toBeVisible()
  company.inside = false
  company.move('store')
  await expect(page.getByRole('button', { name: 'Ask for a code' })).toBeVisible()
})

// Break: load the page anew instead, and a browser that lost its pass for presses never gets another.
test('a browser without its pass for presses is let in anew', async ({ company, page }) => {
  company.door = (step) =>
    step === 'knock' ? CODE : { is: 'in', name: 'Safari at home', press: company.pass }
  await company.open()
  await page.evaluate(async () => {
    localStorage.removeItem('press')
    const { press } = await import('/source.js' as string)
    await press({ item: 1, mark: 'a', again: false }).catch(() => {})
  })
  await page.getByRole('button', { name: 'Ask for a code' }).click()
  await expect(page.getByRole('navigation', { name: 'Views' })).toBeVisible()
  expect(company.sent).toEqual([])
  expect(new URL(page.url()).pathname).toBe('/')
  expect(await page.evaluate(() => localStorage.getItem('press'))).toBe(company.pass)
})
