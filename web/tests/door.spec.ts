import type { Page } from '@playwright/test'
import type { SignInStart } from '../answers.js'
import { expect, test } from './open.js'

const START: SignInStart = {
  challenge: 'AQID',
  providers: [
    { provider: 'mail', name: 'Mail' },
    { provider: 'chat', name: 'Chat' },
  ],
}
const UNTIL = '2099-05-04T10:00:00+00:00'
const PASS = 'b'.repeat(64)
const STATE = 'c'.repeat(64)
/** Who makes the passkeys of Apple's Passwords, as a device names it. */
const APPLE = [0xfb, 0xfc, 0x30, 0x07, 0x15, 0x4e, 0x4e, 0xcc, 0x8c, 0x0b, 0x6e, 0x02, 0x05, 0x57, 0xd7, 0xbd]

const shows = (page: Page, name: string) => page.getByRole('button', { name, exact: true })

/** Gives the browser a device whose passkey signs whatever it is asked; none is there on an address without TLS. */
async function device(page: Page) {
  await page.addInitScript((maker) => {
    const bytes = (...all: number[]) => new Uint8Array(all).buffer
    const kept = { rawId: bytes(9), asked: [] as unknown[] }
    const client = (options: { publicKey: { challenge: Uint8Array } }) => bytes(...options.publicKey.challenge)
    const credentials = {
      get: async (options: { publicKey: { challenge: Uint8Array; userVerification: string } }) => ({
        rawId: kept.rawId,
        response: {
          clientDataJSON: client(options),
          authenticatorData: bytes(options.publicKey.userVerification === 'required' ? 5 : 1),
          signature: bytes(255, 254),
        },
      }),
      create: async (options: { publicKey: { challenge: Uint8Array } }) => ({
        rawId: kept.rawId,
        response: {
          clientDataJSON: client(options),
          getAuthenticatorData: () => bytes(...new Array(37).fill(0), ...maker),
          getPublicKey: () => bytes(7),
        },
      }),
    }
    Object.defineProperty(navigator, 'credentials', { value: credentials })
  }, APPLE)
}

/** Gives the browser a device that refuses, and notes what each new passkey is asked with. */
async function refuses(page: Page) {
  await page.addInitScript(() => {
    const asked: unknown[] = []
    const get = async () => {
      throw new DOMException('Nobody touched it.', 'NotAllowedError')
    }
    const create = async (options: { publicKey: { authenticatorSelection: unknown } }) => {
      asked.push(options.publicKey.authenticatorSelection)
      throw new DOMException('No screen lock.', 'NotSupportedError')
    }
    Object.defineProperty(navigator, 'credentials', { value: { get, create } })
    Object.assign(window, { asked })
  })
}

// Break: swallow the browser's reason, or say nothing of a first passkey, and the owner stands there with none.
test('a passkey not shown says why, and who opens the page for a first one', async ({ company, page }) => {
  await refuses(page)
  company.inside = false
  company.door = () => START
  await company.open()
  await expect(shows(page, 'Passkey')).toBeVisible()
  await expect(page.getByText('No passkey yet?')).toHaveCount(0)
  await shows(page, 'Passkey').click()
  await expect(page.getByText('No passkey was shown.')).toBeVisible()
  await expect(page.locator('.why')).toHaveText('NotAllowedError: Nobody touched it.')
  await expect(page.getByText('No passkey yet? Ask in your chat to have the page opened for a first one.')).toBeVisible()
  await expect(page.getByRole('link')).toHaveCount(0)
  await expect(shows(page, 'Passkey')).toBeEnabled()
})

// Break: leave out `platform`, and a browser offers a code to scan or a security key instead of its own passkey.
test('a new passkey is asked of this device alone, and one not made says why', async ({ company, page }) => {
  await refuses(page)
  company.inside = false
  company.door = () => START
  await company.open('/door/new')
  await shows(page, 'Passkey').click()
  await expect(page.getByText('No passkey was made.')).toBeVisible()
  await expect(page.locator('.why')).toHaveText('NotSupportedError: No screen lock.')
  await expect(page.getByText('No passkey yet?')).toHaveCount(0)
  const asked = await page.evaluate(() => (window as unknown as { asked: unknown[] }).asked)
  expect(asked).toEqual([{ authenticatorAttachment: 'platform', residentKey: 'required', userVerification: 'required' }])
})

// Break: ask it for a passkey all the same: that throws, and every button stays dead.
for (const path of ['/', '/door/new'])
  test(`a browser without passkeys says so at ${path}, and its buttons live on`, async ({ company, page }) => {
    await page.addInitScript(() => Object.defineProperty(navigator, 'credentials', { value: undefined }))
    company.inside = false
    company.door = () => START
    await company.open(path)
    await shows(page, 'Passkey').click()
    await expect(page.getByText('This browser can’t use passkeys. Open the page in Safari.')).toBeVisible()
    await expect(shows(page, 'Mail')).toBeEnabled()
  })

// Break: give the page the kinds that were shown already, and the owner shows one twice and gets no further.
test('two kinds of proofs sign a new browser in, and the page opens by itself', async ({ company, page }) => {
  await device(page)
  const steps: [string, unknown][] = []
  company.inside = false
  company.door = (step, body) => {
    if (step === 'start') return START
    steps.push([step, body])
    if (step === 'passkey') return { is: 'one_more', shown: ['passkey'], until: UNTIL }
    if (step === 'leave') return { is: 'leaves', to: `http://page.test/door/back/mail?state=${STATE}&code=c-1` }
    company.inside = true
    return { is: 'in', press: PASS }
  }
  await company.open()
  await shows(page, 'Passkey').click()
  await expect(page.getByRole('heading', { name: 'One more' })).toBeVisible()
  await expect(shows(page, 'Passkey')).toHaveCount(0)
  await shows(page, 'Mail').click()
  await expect(page.getByRole('navigation', { name: 'Views' })).toBeVisible()
  expect(steps).toEqual([
    ['passkey', { number: 'CQ', told: { client: 'AQID', device: 'BQ' }, signature: '__4' }],
    ['leave', { provider: 'mail', errand: 'sign_in' }],
    ['back', { state: STATE, code: 'c-1' }],
  ])
  expect(new URL(page.url()).pathname).toBe('/')
  expect(await page.evaluate(() => [localStorage.getItem('press'), sessionStorage.length])).toEqual([PASS, 0])
})

// Break: ask the server for what a passkey signs once the button is clicked, and Safari offers none: the click is over.
test('a passkey is offered with the click, without another question', async ({ company, page }) => {
  await device(page)
  company.inside = false
  let open = true
  company.door = (step) => (step === 'start' ? (open ? START : undefined) : { is: 'one_more', shown: ['passkey'], until: UNTIL })
  await company.open()
  await expect(shows(page, 'Passkey')).toBeVisible()
  open = false
  const sent = page.waitForRequest('**/door/passkey')
  await shows(page, 'Passkey').click()
  await sent
})

// Break: send the code on first, and it stands in the address, and in the browser's history, while the answer is out.
test('the code of a provider leaves the address before anybody is asked', async ({ company, page }) => {
  company.inside = false
  let at = ''
  company.door = (step) => {
    if (step !== 'back') return START
    at = page.url()
    return undefined
  }
  await company.open(`/door/back/mail?state=${STATE}&code=c-1`)
  await expect(page.getByText('That did not sign you in.')).toBeVisible()
  await expect(shows(page, 'Mail')).toBeEnabled()
  expect(at).toBe('http://page.test/')
  await page.reload()
  await expect(page.getByRole('heading', { name: 'Sign in' })).toBeVisible()
})

// Break: leave out what an account is called, or where the passkey lies, and the owner types a code for a stranger's.
test('new proofs stand beside the one code that takes them', async ({ company, page }) => {
  await device(page)
  company.inside = false
  let typed = false
  const errands: unknown[] = []
  company.door = (step, body) => {
    switch (step) {
      case 'start':
        errands.push(body)
        return START
      case 'new-passkey':
        expect(body).toMatchObject({ passkey: { number: 'CQ', key: 'Bw' }, told: { client: 'AQID' } })
        return { is: 'code', code: 'K7P4-Q2MX', brought: [{ kind: 'passkey', called: null }], until: UNTIL }
      case 'leave':
        return { is: 'leaves', to: `http://page.test/door/back/mail?state=${STATE}&code=c-1` }
      case 'back': {
        const brought = [
          { kind: 'passkey' as const, called: null },
          { kind: { account: 'mail' }, called: 'ada@example.com' },
        ]
        return { is: 'code', code: 'R3T9-W8HN', brought, until: UNTIL }
      }
      default:
        if (!typed) return { is: 'waits', until: UNTIL }
        company.inside = true
        return { is: 'in', press: PASS }
    }
  }
  await company.open('/door/new')
  await shows(page, 'Passkey').click()
  await expect(page.getByText('K7P4-Q2MX')).toBeVisible()
  await expect(page.getByText('A passkey in Apple’s Passwords')).toBeVisible()
  await expect(shows(page, 'Passkey')).toHaveCount(0)
  await shows(page, 'Mail').click()
  await expect(page.getByText('R3T9-W8HN')).toBeVisible()
  await expect(page.getByText('K7P4-Q2MX')).toHaveCount(0)
  await expect(page.getByText('Mail: ada@example.com')).toBeVisible()
  await expect(page.getByText('A passkey in Apple’s Passwords')).toBeVisible()
  await page.reload()
  await expect(page.getByText('R3T9-W8HN')).toBeVisible()
  expect(new Set(errands)).toEqual(new Set(['join']))
  typed = true
  await expect(page.getByRole('navigation', { name: 'Views' })).toBeVisible()
})

// Break: go on showing a code that has run out, and the owner types one that nobody can use.
test('a code that has run out goes, and new proofs can be brought again', async ({ company, page }) => {
  await device(page)
  company.inside = false
  company.door = (step) => {
    if (step === 'start') return START
    if (step === 'joins') return { is: 'gone' }
    return { is: 'code', code: 'K7P4-Q2MX', brought: [{ kind: 'passkey', called: null }], until: UNTIL }
  }
  await company.open('/door/new')
  await shows(page, 'Passkey').click()
  await expect(page.getByText('That code has run out')).toBeVisible()
  await expect(shows(page, 'Passkey')).toBeEnabled()
  await expect(page.getByText('K7P4-Q2MX')).toHaveCount(0)
})

test('a browser without an answer can ask again', async ({ company, page }) => {
  company.inside = false
  await company.open()
  const again = shows(page, 'Ask again')
  await expect(again).toBeVisible()
  company.door = () => START
  await again.click()
  await expect(shows(page, 'Chat')).toBeVisible()
})

// Break: leave the page as it stands, and a browser whose sign-in ended goes on showing what it read.
test('a browser whose sign-in ended sees the door at its next question', async ({ company, page }) => {
  await company.open()
  await expect(page.getByRole('navigation', { name: 'Views' })).toBeVisible()
  company.inside = false
  company.door = () => START
  company.move('store')
  await expect(shows(page, 'Passkey')).toBeVisible()
})

// Break: load the page anew instead, and a browser that lost its pass for presses never gets another.
test('a browser without its pass for presses signs in anew', async ({ company, page }) => {
  await device(page)
  company.door = (step) => (step === 'start' ? START : { is: 'in', press: company.pass })
  await company.open()
  await page.evaluate(async () => {
    localStorage.removeItem('press')
    const { press } = await import('/source.js' as string)
    await press({ item: 1, mark: 'a' }).catch(() => {})
  })
  await shows(page, 'Passkey').click()
  await expect(page.getByRole('navigation', { name: 'Views' })).toBeVisible()
  expect(company.sent).toEqual([])
  expect(new URL(page.url()).pathname).toBe('/')
  expect(await page.evaluate(() => localStorage.getItem('press'))).toBe(company.pass)
})

// Break: leave out what is not written, and the owner takes a page for closed that a restart opens.
test('the owner signs out here, everywhere, or closes the page', async ({ company, page }) => {
  const steps: [string, unknown][] = []
  company.door = (step, body) => {
    steps.push([step, body])
    return steps.length === 1 ? undefined : { is: 'out', written: steps.length === 2 }
  }
  await company.open()
  await page.getByRole('button', { name: 'More' }).click()
  await page.getByRole('link', { name: 'Sign out' }).click()
  await shows(page, 'Sign out here').click()
  await expect(page.getByText('That did not work.')).toBeVisible()
  expect(await page.evaluate(() => localStorage.getItem('press'))).not.toBeNull()
  await shows(page, 'Sign out everywhere').click()
  await expect(page.getByRole('heading', { name: 'Signed out' })).toBeVisible()
  await expect(page.getByText('written down yet')).toHaveCount(0)
  expect(await page.evaluate(() => localStorage.getItem('press'))).toBeNull()
  await page.goto('http://page.test/door/out')
  await shows(page, 'Close the page').click()
  await expect(page.getByRole('heading', { name: 'The page is closed' })).toBeVisible()
  await expect(page.getByText('so a restart would open the page again. It is tried again by itself.')).toBeVisible()
  expect(steps).toEqual([['out', 'here'], ['out', 'all'], ['out', 'page']])
})

test('a browser that is signed in no more is told that nothing was ended', async ({ company, page }) => {
  company.inside = false
  company.door = (step) => (step === 'out' ? { is: 'gone' } : undefined)
  await company.open('/door/out')
  await shows(page, 'Close the page').click()
  await expect(page.getByRole('heading', { name: 'Nothing was ended' })).toBeVisible()
  await expect(page.locator('main')).toContainText('Sign in, then do it again.')
  await expect(page.getByRole('link', { name: 'Sign in again' })).toBeVisible()
})
