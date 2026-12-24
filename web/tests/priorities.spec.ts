import type { Page } from '@playwright/test'
import { type Company, expect, test } from './open.js'

const orbit = (page: Page, name: string) => page.locator('#priorities section').filter({ hasText: new RegExp(`^${name} \\d`) })
const words = (company: Company) => company.sent.flatMap((sent) => (sent.send === 'word' ? [sent.word] : []))

/** A daemon that writes each word down. */
const writes: Company['press'] = (sent) => {
  if (sent.send === 'ask') return { ask: { sentence: 'Garden shop to Next', mark: 'c4' } }
  if (sent.send === 'word') return { said: { id: 'W-0001', sentence: 'Garden shop to Next', undoable: sent.word.says !== 'undo' } }
}

// Breaks: move the task on the page alone; or leave it where it was put once the answers say otherwise.
test('another orbit moves the task at once, shows who switches, and can be undone', async ({ company, page }, info) => {
  company.press = writes
  await company.open('/#priorities')
  await expect(orbit(page, 'Now').locator('.name')).toHaveText(['Garden shop', 'Bus times'])
  await expect(orbit(page, 'Next').locator('.name')).toHaveText(['Recipe book'])
  await expect(orbit(page, 'Later').locator('.name')).toHaveText(['Old maps'])
  await expect(orbit(page, 'Not placed yet').locator('.name')).toHaveText(['Choir plan'])
  await expect(orbit(page, 'Later')).toContainText('nobody on it')

  const choice = page.getByRole('combobox', { name: 'Orbit of Garden shop' })
  await choice.focus()
  await choice.selectOption('Next')
  await expect(orbit(page, 'Next').locator('.name')).toHaveText(['Recipe book', 'Garden shop'])
  await expect(choice).toBeFocused()
  const follows = page.locator('#priorities aside')
  await expect(follows).toContainText('Garden shop to Next')
  await expect(follows).toContainText('Moved.')
  await expect(follows.locator('li')).toHaveText(['rev-1 to Bus times'])
  expect(words(company)).toEqual([{ says: 'orbit', task: 'T-0001', to: 'next' }])
  const wider = await page.evaluate(() => document.documentElement.scrollWidth > innerWidth)
  expect(wider).toBe(false)
  await page.screenshot({ path: info.outputPath('priorities.png'), fullPage: true })

  await follows.getByRole('button', { name: 'Undo' }).click()
  await expect(orbit(page, 'Next').locator('.name')).toHaveText(['Recipe book'])
  await expect(follows).toContainText('Garden shop to Now')
  await expect(follows).toContainText('Moved.')
  await expect(follows.getByRole('button')).toBeHidden()
  expect(words(company)[1]).toEqual({ says: 'undo', word: 'W-0001' })

  company.answers['page.tasks']!.tasks[0]!.orbit = 'later'
  company.move('store')
  await expect(orbit(page, 'Later').locator('.name')).toContainText(['Garden shop'])
})

// Breaks: leave a refused task on its new orbit; send a line without an answer as a new one; or keep
// it on its new orbit once the next answers have it elsewhere.
test('a refused move goes back and says why, and one without an answer goes again as the same', async ({ company, page }) => {
  company.press = (sent) => (sent.send === 'ask' ? { refused: 'All work stands still.' } : undefined)
  await company.open('/#priorities')
  const choice = page.getByRole('combobox', { name: 'Orbit of Garden shop' })
  await choice.selectOption('Next')
  const follows = page.locator('#priorities aside')
  await expect(follows).toContainText('Garden shop was not moved')
  await expect(follows).toContainText('All work stands still.')
  await expect(orbit(page, 'Now').locator('.name')).toHaveText(['Garden shop', 'Bus times'])

  company.press = (sent) => (sent.send === 'ask' ? { ask: { sentence: 'Garden shop to Next', mark: 'c4' } } : undefined)
  await choice.selectOption('Next')
  await expect(follows).toContainText('No answer came.')
  await expect(orbit(page, 'Next').locator('.name')).toHaveText(['Recipe book', 'Garden shop'])
  company.move('store')
  await expect(orbit(page, 'Now').locator('.name')).toHaveText(['Garden shop', 'Bus times'])
  company.press = writes
  await follows.getByRole('button', { name: 'Send it again' }).click()
  await expect(follows).toContainText('Moved.')
  const forms = company.sent.flatMap((sent) => (sent.send === 'word' ? [sent.form] : []))
  expect(forms).toHaveLength(2)
  expect(new Set(forms).size).toBe(1)
})

// Breaks: keep an unanswered task on its new orbit after another move; or tell of the latest move alone.
test('a move that failed is told, and leaves its task in place, also after another move', async ({ company, page }) => {
  const asked = { ask: { sentence: 'Garden shop to Next', mark: 'c4' } }
  company.press = (sent) => (sent.send === 'ask' ? asked : undefined)
  await company.open('/#priorities')
  const follows = page.locator('#priorities aside')
  await page.getByRole('combobox', { name: 'Orbit of Garden shop' }).selectOption('Next')
  await expect(follows).toContainText('No answer came.')
  company.press = writes
  await page.getByRole('combobox', { name: 'Orbit of Old maps' }).selectOption('Now')
  await expect(follows).toContainText('Moved.')
  await expect(orbit(page, 'Now').locator('.name')).toHaveText(['Garden shop', 'Bus times', 'Old maps'])

  let refuse = () => {}
  company.press = (sent) => {
    if (sent.send !== 'ask' || !('task' in sent.word) || sent.word.task !== 'T-0001') return writes(sent)
    return new Promise((done) => {
      refuse = () => done({ refused: 'All work stands still.' })
    })
  }
  await page.getByRole('combobox', { name: 'Orbit of Garden shop' }).selectOption('Later')
  await page.getByRole('combobox', { name: 'Orbit of Recipe book' }).selectOption('Later')
  await expect(follows).toContainText('Recipe book to Later')
  refuse()
  await expect(follows).toContainText('All work stands still.')
  await expect(orbit(page, 'Now').locator('.name')).toHaveText(['Garden shop', 'Bus times', 'Old maps'])
  await expect(orbit(page, 'Later').locator('.name')).toHaveText(['Recipe book'])
})

test('a task is unplaced only as long as nobody has placed it', async ({ company, page }) => {
  await company.open('/#priorities')
  const choices = (task: string) => page.getByRole('combobox', { name: `Orbit of ${task}` }).locator('option')
  await expect(choices('Choir plan')).toHaveText(['Not placed yet', 'Now', 'Next', 'Later'])
  await expect(choices('Old maps')).toHaveText(['Now', 'Next', 'Later'])
})

test('a move on its way stays when the tasks change, and goes with what may no longer be shown', async ({ company, page }) => {
  await company.open('/#priorities')
  await expect(page.locator('#read')).toContainText('Read at')
  const choice = page.getByRole('combobox', { name: 'Orbit of Old maps' })
  let answer = () => {}
  company.press = (sent) => (sent.send === 'ask' ? new Promise((done) => { answer = () => done(undefined) }) : undefined)
  await choice.selectOption('Now')
  const follows = page.locator('#priorities aside')
  await expect(follows).toContainText('On its way')
  company.answers['page.tasks']!.tasks.shift()
  company.move('store')
  const names = page.locator('#priorities .name')
  await expect(names).toHaveText(['Bus times', 'Old maps', 'Recipe book', 'Choir plan'])
  await expect(choice).toHaveValue('now')
  delete company.answers['page.tasks']
  company.move('unnamed')
  await expect(names).toHaveCount(0)
  await expect(follows).toBeHidden()
  answer()
  await expect(page.locator('#priorities .none')).toHaveText('The tasks have no answer now.')
})

test('a card opens over the priorities, and "back" returns to them', async ({ company, page }) => {
  await company.open('/#priorities')
  await page.locator('#priorities').getByRole('button', { name: 'Garden shop' }).click()
  const card = page.getByRole('dialog', { name: 'Garden shop' })
  await expect(card).toBeVisible()
  await expect(page.locator('#read')).toContainText('Read at')
  company.answers['page.tasks']!.tasks[0].filled = { done: 19, all: 25 }
  company.move('store')
  await expect(card).toContainText('19 of 25 pieces done')
  await expect(page.locator('#priorities')).toBeVisible()
  await page.goBack()
  await expect(page).toHaveURL('http://page.test/#priorities')
  await expect(page.locator('#priorities')).toBeVisible()
})
