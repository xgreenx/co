import type { Page } from '@playwright/test'
import type { Ready, Stand } from '../answers.js'
import { type Company, expect, test } from './open.js'

const pressed: Stand = { is: 'pressed', at: '2026-05-04T11:00:00Z', link: null }
/** What the device below signs for the challenge `AQID`, as the page sends it. */
const SIGNED = { number: 'CQ', told: { client: 'AQID', device: 'BQ' }, signature: '__4' }

/** Gives the browser a passkey that signs whatever it is asked, or shows none. */
async function device(page: Page, shows: boolean) {
  await page.addInitScript((shows) => {
    const bytes = (...all: number[]) => new Uint8Array(all).buffer
    const get = async (options: { publicKey: { challenge: Uint8Array } }) => {
      if (!shows) throw new DOMException('closed', 'NotAllowedError')
      const response = { clientDataJSON: bytes(...options.publicKey.challenge), authenticatorData: bytes(5), signature: bytes(255, 254) }
      return { rawId: bytes(9), response }
    }
    Object.defineProperty(navigator, 'credentials', { value: { get } })
  }, shows)
}

/** The merge on the list, which takes the passkey. */
function merge(company: Company) {
  const { stand } = company.answers['page.waits']!.items[1]
  const ready = stand as Ready
  ready.shown.passkey = true
  return ready
}
const button = (page: Page) => page.locator('#waits details[open] .press')

// Break: ask the server for what the passkey signs once the button is clicked, and Safari offers none: the click is over.
test('a press over the internet carries what the passkey signed, asked for before the click', async ({ company, page }) => {
  await device(page, true)
  merge(company)
  company.press = () => pressed
  let open = true
  company.challenge = () => (open ? 'AQID' : undefined)
  await company.open('/#waits/2')
  await expect.poll(() => company.challenged).toEqual([{ send: 'press', item: 2, mark: '5f1c' }])
  open = false
  await button(page).click()
  await expect(page.locator('#waits details[open]')).toContainText('It runs.')
  expect(company.signed).toEqual([SIGNED])
})

// Break: get ready for the list's button alone, and a press on the card finds no challenge when it is clicked.
test("a task's card asks for it before the click too", async ({ company, page }) => {
  await device(page, true)
  merge(company)
  company.press = () => pressed
  let open = true
  company.challenge = () => (open ? 'AQID' : undefined)
  await company.open('/#task/T-0001')
  await expect.poll(() => company.challenged).toEqual([{ send: 'press', item: 2, mark: '5f1c' }])
  open = false
  const card = page.getByRole('dialog', { name: 'Garden shop' })
  await card.getByRole('button', { name: 'Open Needs you' }).click({ position: { x: 20, y: 12 } })
  await card.locator('.ask', { hasText: 'Merge the calendar' }).locator('.press').click()
  await expect.poll(() => company.signed).toEqual([SIGNED])
})

test('without the passkey nothing is pressed, and the page says so', async ({ company, page }) => {
  await device(page, false)
  merge(company)
  company.challenge = () => 'AQID'
  await company.open('/#waits/2')
  await button(page).click()
  await expect(page.locator('#waits details[open]')).toContainText('Nothing was pressed: your passkey was not shown.')
  expect(company.sent).toEqual([])
  await expect(button(page)).toBeEnabled()
})

test('at home a click presses, without the passkey', async ({ company, page }) => {
  merge(company)
  company.press = () => pressed
  await company.open('/#waits/2')
  await button(page).click()
  await expect(page.locator('#waits details[open]')).toContainText('It runs.')
  expect(company.signed).toEqual([undefined])
})

// Break: ask for the passkey at each item, and the owner touches it once for every one.
test('several at once take the passkey once, for all of them', async ({ company, page }) => {
  await device(page, true)
  const { items } = company.answers['page.waits']!
  const ready = merge(company)
  for (const item of items) item.stand = { is: 'ready', ...structuredClone(ready), mark: `aa${item.n}` }
  company.challenge = () => 'AQID'
  await company.open('/#waits')
  await page.locator('#choose-all').check()
  await page.locator('#press-chosen').click()
  await expect.poll(() => company.signed).toEqual([SIGNED])
  expect(company.sent).toEqual([{ send: 'press_list', items: items.map(({ n }) => ({ item: n, mark: `aa${n}` })) }])
})
