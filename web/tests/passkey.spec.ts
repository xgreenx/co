import type { Page } from '@playwright/test'
import type { Ready, Stand } from '../answers.js'
import { sample } from './answers.js'
import { type Company, expect, test } from './open.js'

/** The mark of the merge on the list. */
const MARK = (sample()['page.waits']!.items[1]!.stand as Ready).mark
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
  await expect.poll(() => company.challenged).toEqual([{ send: 'press', item: 2, mark: MARK }])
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
  await expect.poll(() => company.challenged).toEqual([{ send: 'press', item: 2, mark: MARK }])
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

// Break: let what a browser without passkeys throws through, and the button never comes back.
test('a browser without passkeys presses nothing, and the page says so', async ({ company, page }) => {
  await page.addInitScript(() => Object.defineProperty(navigator, 'credentials', { value: undefined }))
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

// Break: let go of what the passkey signs before the next one is there, and a click in between finds none.
test('a renewal that has no answer leaves what the passkey signs', async ({ company, page }) => {
  await device(page, true)
  await page.clock.install()
  merge(company)
  company.press = () => pressed
  let open = true
  company.challenge = () => (open ? 'AQID' : undefined)
  await company.open('/#waits/2')
  await expect.poll(() => company.challenged.length).toBe(1)
  open = false
  await page.clock.runFor(61_000)
  await expect.poll(() => company.challenged.length).toBe(2)
  await button(page).click()
  await expect.poll(() => company.signed).toEqual([SIGNED])
})

// Break: ask again each minute where a click is enough.
test('at home the page asks once', async ({ company, page }) => {
  await page.clock.install()
  merge(company)
  await company.open('/#waits/2')
  await expect.poll(() => company.challenged.length).toBe(1)
  await page.clock.runFor(181_000)
  expect(company.challenged.length).toBe(1)
})

// Break: ask only for the one that stands open at the first draw, and one that the owner opens himself has none.
test('an item opened by hand is asked for as it opens', async ({ company, page }) => {
  await device(page, true)
  merge(company)
  company.challenge = () => 'AQID'
  await company.open('/#waits')
  await page.locator('#waits summary', { hasText: 'Merge the calendar' }).click()
  await expect.poll(() => company.challenged).toEqual([{ send: 'press', item: 2, mark: MARK }])
})

// Break: ask again for what gave way to a newer one, and each draw asks for all that stand on the card.
test('with many on a card, each is asked for once', async ({ company, page }) => {
  const waits = company.answers['page.waits']!
  const ready = merge(company)
  const [first] = waits.items
  waits.items = Array.from({ length: 10 }, (_, at) => ({
    ...structuredClone(first),
    n: at + 1,
    stand: { is: 'ready', ...structuredClone(ready), mark: `aa${at + 1}` },
  }))
  company.challenge = () => 'AQID'
  await company.open('/#task/T-0001')
  await expect.poll(() => new Set(company.challenged.map((sent) => JSON.stringify(sent))).size).toBe(10)
  const card = page.getByRole('dialog', { name: 'Garden shop' })
  await card.getByRole('button', { name: 'Open Needs you' }).click({ position: { x: 20, y: 12 } })
  waits.items[9].what = 'Another name'
  company.move('waits')
  await expect(card.locator('.asks')).toContainText('Another name')
  expect(company.challenged.length).toBe(10)
})
