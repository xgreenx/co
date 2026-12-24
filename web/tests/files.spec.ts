import type { Page } from '@playwright/test'
import type { Attached, Sent } from '../answers.js'
import { type Company, expect, test } from './open.js'

interface Given {
  name: string
  type: string
  body: Buffer
}

const dialog = (page: Page) => page.locator('dialog.say')
const words = (company: Company) => company.sent.filter((sent): sent is Extract<Sent, { send: 'word' }> => sent.send === 'word')
const text = (name: string, body = 'a line'): Given => ({ name, type: 'text/plain', body: Buffer.from(body) })
const picture = async (page: Page, name = 'button.png', type = 'image/png'): Promise<Given> => ({ name, type, body: await page.screenshot() })

/** Pastes or drops files at `at`, with what else the clipboard holds of the same thing. */
async function gives(page: Page, how: 'paste' | 'drop', at: string, files: Given[], beside: Record<string, string> = {}) {
  const given = files.map(({ body, ...file }) => ({ ...file, body: body.toString('base64') }))
  return page.locator(at).evaluate((place, { how, given, beside }) => {
    const data = new DataTransfer()
    for (const { name, type, body } of given) data.items.add(new File([Uint8Array.from(atob(body), (one) => one.charCodeAt(0))], name, { type }))
    for (const [type, words] of Object.entries(beside)) data.setData(type, words)
    const options = { bubbles: true, cancelable: true }
    const event = how === 'paste' ? new ClipboardEvent('paste', { ...options, clipboardData: data }) : new DragEvent('drop', { ...options, dataTransfer: data })
    return !place.dispatchEvent(event)
  }, { how, given, beside })
}

/** The form of an answer in the owner's own words, in a company that writes each word down. */
async function answering(company: Company, page: Page) {
  company.press = (sent) => {
    if (sent.send === 'ask') return { ask: { sentence: 'Item 1: a file', mark: 'c4' } }
    if (sent.send === 'word') return { said: { id: 'W-0001', sentence: 'Item 1: a file', undoable: false } }
  }
  await company.open('/#waits/1')
  await page.locator('#waits details[open]').getByRole('button', { name: 'Another answer' }).click()
  await expect(dialog(page).getByRole('textbox')).toBeVisible()
  return { form: dialog(page), rows: dialog(page).locator('.field li'), send: dialog(page).getByRole('button', { name: 'Send', exact: true }) }
}

test('files are pasted, dropped and picked, and go out with the text', async ({ company, page }, info) => {
  const { form, rows, send } = await answering(company, page)
  await expect(send).toBeDisabled()
  await form.getByRole('textbox').fill('This button is off')
  expect(await gives(page, 'paste', 'dialog.say textarea', [await picture(page)])).toBe(true)
  await expect(rows.locator('img')).toHaveJSProperty('complete', true)
  expect(await gives(page, 'drop', 'dialog.say h2', [text('notes.txt')])).toBe(true)
  const picker = page.waitForEvent('filechooser')
  await form.getByRole('button', { name: 'Add files' }).click()
  await (await picker).setFiles({ name: 'plan.pdf', mimeType: 'application/pdf', buffer: Buffer.alloc(1_234_567) })
  await expect(rows.locator('.name')).toHaveText(['button.png', 'notes.txt', 'plan.pdf'])
  await expect(rows.locator('small')).toHaveText([/[KM]B$/, '6 bytes', '2 MB'])
  await page.screenshot({ path: info.outputPath('field.png') })
  await form.getByRole('button', { name: 'Take out notes.txt' }).click()
  await send.click()
  await expect(form).toContainText('Written down as W-0001.')
  const files = [{ sum: 's1', name: 'button.png' }, { sum: 's3', name: 'plan.pdf' }]
  expect(company.sent[0]).toMatchObject({ send: 'ask', files })
  expect(words(company)[0]).toMatchObject({ word: { says: 'answer', text: 'This button is off' }, files, mark: 'c4' })
})

test('a sent picture stands in the talk, and any other file by its name', async ({ company, page }, info) => {
  await company.open()
  const { body } = await picture(page)
  company.files.set('s1', body)
  const files: Attached[] = [
    { sum: 's1', name: 'button.png', kind: 'png', size: body.length },
    { sum: 's2', name: 'plan.pdf', kind: 'pdf', size: 1_234_567 },
    { sum: 's3', name: 'notes.txt', kind: 'text', size: 6 },
  ]
  const said = company.answers['page.talk']?.entries[0]
  if (said?.kind !== 'word') throw new Error('no word')
  said.files = files
  await page.evaluate(() => (location.hash = '#task/T-0001'))
  await page.getByRole('button', { name: /^Chat/ }).click()
  const shown = page.locator('#card .talk .files')
  // The chat opens at the oldest question, and a picture is read once it comes into sight.
  await shown.getByRole('link', { name: 'button.png' }).scrollIntoViewIfNeeded()
  await expect.poll(() => shown.locator('img').evaluate((one: HTMLImageElement) => one.naturalWidth)).toBeGreaterThan(0)
  await expect(shown.getByRole('link', { name: 'plan.pdf 2 MB' })).toHaveAttribute('download', 'plan.pdf')
  await expect(shown.getByRole('link', { name: 'notes.txt 6 bytes' })).toHaveAttribute('href', '/files/s3')
  await page.screenshot({ path: info.outputPath('talk.png') })
})

test('a file that did not arrive says so, and goes again or is taken out', async ({ company, page }) => {
  const { form, rows, send } = await answering(company, page)
  const answers = [507, 500, 'text' as const]
  company.file = () => answers.shift() ?? 'text'
  await form.getByRole('textbox').fill('See the notes')
  await gives(page, 'paste', 'dialog.say textarea', [text('notes.txt')])
  await expect(rows).toContainText('There is no room for it now.')
  await expect(send).toBeDisabled()
  await rows.getByRole('button', { name: 'Try again' }).click()
  await expect(rows).toContainText('It did not arrive.')
  await rows.getByRole('button', { name: 'Try again' }).click()
  await expect(rows).toContainText('6 bytes')
  await expect(send).toBeEnabled()
  await rows.getByRole('button', { name: 'Take out notes.txt' }).click()
  await expect(rows).toHaveCount(0)
  await send.click()
  await expect(form).toContainText('Written down as W-0001.')
  expect(words(company)[0]).not.toHaveProperty('files')
})

test('what cannot go says so at once, and the text and the other files stay', async ({ company, page }) => {
  const { form, rows } = await answering(company, page)
  await form.getByRole('textbox').fill('Look')
  await page.locator('dialog.say textarea').evaluate((place) => {
    const data = new DataTransfer()
    data.items.add(new File([new Uint8Array(50 * 1024 * 1024 + 1)], 'film.mov'))
    data.items.add(new File([], 'nothing.txt'))
    for (let n = 1; n <= 11; n++) data.items.add(new File(['a line'], `${n}.txt`))
    place.dispatchEvent(new ClipboardEvent('paste', { bubbles: true, cancelable: true, clipboardData: data }))
  })
  const told = form.locator('.field > .changed')
  await expect(told).toHaveText('film.mov has 53 MB: 50 MB at most. nothing.txt is empty. 10 files at most go with one text.')
  await expect(rows).toHaveCount(10)
  await expect(rows.getByText('On its way')).toHaveCount(0)
  await expect(form.getByRole('button', { name: 'Add files' })).toBeDisabled()
  await expect(form.getByRole('textbox')).toHaveValue('Look')
})

test('an unsent text keeps its files when the form is closed', async ({ company, page }) => {
  const { form, rows } = await answering(company, page)
  await gives(page, 'paste', 'dialog.say textarea', [text('notes.txt')])
  await expect(rows).toContainText('6 bytes')
  await form.getByRole('button', { name: 'Not now' }).click()
  await page.locator('#waits details[open]').getByRole('button', { name: 'Another answer' }).click()
  await expect(rows).toContainText('notes.txt')
  await form.getByRole('button', { name: 'Send', exact: true }).click()
  await form.getByRole('button', { name: 'Close' }).click()
  await expect(page.locator('#waits details[open]')).toContainText('You answered: a file')
})

test('a piece of a table is pasted as its text, not as its picture', async ({ company, page }) => {
  const { rows } = await answering(company, page)
  const table = { 'text/plain': 'one', 'text/html': '<td>one</td>' }
  expect(await gives(page, 'paste', 'dialog.say textarea', [await picture(page)], table)).toBe(false)
  await expect(rows).toHaveCount(0)
})

test('an iPhone\u2019s photo goes out as a JPEG', async ({ company, page }) => {
  const { rows } = await answering(company, page)
  // Playwright gives no body of a file that WebKit sends.
  await page.evaluate(() => {
    const send = window.fetch
    window.fetch = async (to, how) => {
      if (how?.body instanceof File) document.body.dataset.sent = `${new Uint8Array(await how.body.slice(0, 3).arrayBuffer())}`
      return send(to, how)
    }
  })
  // The browser reads a picture by its bytes, whatever its name says.
  await gives(page, 'paste', 'dialog.say textarea', [await picture(page, 'IMG_1.HEIC', 'image/heic')])
  await expect(rows.locator('.name')).toHaveText('IMG_1.jpg')
  await expect(rows.locator('small')).toHaveText(/[KM]B$/)
  await expect(page.locator('body')).toHaveAttribute('data-sent', '255,216,255')
})

test('a file dropped beside the form does not replace the page', async ({ company, page }) => {
  const { rows } = await answering(company, page)
  expect(await gives(page, 'drop', '#waits', [text('notes.txt')])).toBe(true)
  await expect(rows).toHaveCount(0)
})
