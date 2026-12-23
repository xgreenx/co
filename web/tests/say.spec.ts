import type { Page } from '@playwright/test'
import type { Sent } from '../answers.js'
import { type Company, expect, test } from './open.js'

const dialog = (page: Page) => page.locator('dialog.say')
const press = (page: Page, name: string) => dialog(page).getByRole('button', { name, exact: true }).click()
const words = (company: Company) => company.sent.filter((sent): sent is Extract<Sent, { send: 'word' }> => sent.send === 'word')

/** A daemon that writes each word down as the sentence given here. */
function writes(company: Company, sentence: string) {
  company.press = (sent) => (sent.send === 'ask' ? { ask: { sentence, mark: 'c4' } } : { said: { id: 'W-0001', sentence } })
}

test('an answer goes out only after its sentence was read, with the mark of the item', async ({ company, page }, info) => {
  const sentence = 'Item 1, \u201cOffer delivery on Sundays?\u201d: yes, from July'
  writes(company, sentence)
  await company.open('/#waits/1')
  await page.locator('#waits details[open]').getByRole('button', { name: 'Answer: yes' }).click()
  await dialog(page).getByRole('textbox').fill('yes, from July')
  await page.screenshot({ path: info.outputPath('form.png') })
  await press(page, 'Send')
  await expect(dialog(page)).toContainText(sentence)
  await page.screenshot({ path: info.outputPath('sentence.png') })
  const word = { says: 'answer' as const, item: 1, mark: 'a1', text: 'yes, from July' }
  expect(company.sent).toEqual([{ send: 'ask', word }])
  await press(page, 'Yes, send it')
  await expect(dialog(page)).toContainText('Written down as W-0001.')
  expect(words(company)).toEqual([{ send: 'word', form: expect.stringMatching(/^[0-9a-f]{32}$/), word, mark: 'c4' }])
})

test('a word without an answer goes again as the same one', async ({ company, page }) => {
  writes(company, 'Stop all work.')
  const { press: answers } = company
  company.press = (sent) => (words(company).length === 1 ? undefined : answers(sent))
  await company.open()
  await page.getByRole('button', { name: 'Stop all work' }).click()
  await press(page, 'Yes, send it')
  await expect(dialog(page)).toContainText('it still counts once')
  await press(page, 'Send it again')
  await expect(dialog(page)).toContainText('Written down as W-0001.')
  const [first, again] = words(company)
  expect(again).toEqual(first)
})

test('a refusal keeps what was typed, and shows a character that shows nothing itself', async ({ company, page }) => {
  company.press = () => ({ refused: 'That holds a credential.' })
  await company.open()
  await page.getByRole('button', { name: 'New task' }).click()
  await dialog(page).getByRole('textbox').fill('pay\u202ella')
  await expect(dialog(page).locator('mark')).toHaveText('U+202E')
  await press(page, 'Send')
  await expect(dialog(page)).toContainText('That holds a credential.')
  await expect(dialog(page).getByRole('textbox')).toHaveValue('pay\u202ella')
  expect(words(company)).toEqual([])
})

test('a move can be taken back at once, by its number', async ({ company, page }) => {
  writes(company, 'Garden shop goes to Next.')
  await company.open()
  await page.locator('#shape').getByRole('button', { name: /Garden shop/ }).first().click()
  await page.getByRole('button', { name: 'Move to Next' }).click()
  await press(page, 'Yes, send it')
  await press(page, 'Take it back')
  await press(page, 'Yes, send it')
  await expect(dialog(page)).toContainText('Written down as W-0001.')
  await expect(dialog(page).getByRole('button')).toHaveText(['Close'])
  const [move, undo] = words(company)
  expect(move?.word).toMatchObject({ says: 'orbit', to: 'next' })
  expect(undo?.word).toEqual({ says: 'undo', word: 'W-0001' })
  expect(undo?.form).not.toBe(move?.form)
})

test('a role gets one more or one fewer, and red stays for what waits', async ({ company, page }, info) => {
  writes(company, 'One fewer developer.')
  await company.open('/#roles/developer')
  await page.locator('#roles').getByRole('button', { name: 'One fewer' }).click()
  await expect(dialog(page)).toContainText('One fewer developer.')
  await page.screenshot({ path: info.outputPath('calm.png') })
  const edge = () => dialog(page).evaluate((shown) => getComputedStyle(shown).borderTopColor)
  const calm = await edge()
  await press(page, 'Yes, send it')
  expect(words(company)[0]?.word).toEqual({ says: 'staff', role: 'developer', more: false })
  await press(page, 'Close')
  await page.evaluate(() => (location.hash = '#waits/1'))
  await page.locator('#waits details[open]').getByRole('button', { name: 'Later' }).click()
  await expect(dialog(page)).toBeVisible()
  expect(await edge()).not.toBe(calm)
})
