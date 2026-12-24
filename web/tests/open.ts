// Opens the page without a server: the browser gets each file and each answer from here.

import { readFile } from 'node:fs/promises'
import { extname } from 'node:path'
import { test as base, type Page } from '@playwright/test'
import type { AskedWord, AtDoor, DockerAsked, Freeing, PressedList, Refused, SaidWord, Sent, SignInStart, Stand, Stored, Switched } from '../answers.js'
import { type Answers, marks, sample } from './answers.js'

const TYPES: Record<string, string> = { '.html': 'text/html', '.css': 'text/css', '.js': 'text/javascript', '.webp': 'image/webp' }

/** What a press is answered. */
type Answer = Stand | PressedList | Freeing | DockerAsked | Switched | Refused | AskedWord | SaidWord | undefined

export class Company {
  answers: Partial<Answers> = sample()
  marks = { ...marks }
  /** The bytes of the page's own files that the browser asked for. */
  bytes = 0
  /** What the browser gets in place of a style. */
  styled = (css: string) => css
  /** A route here answers only once its promise has resolved. */
  held: Partial<Record<keyof Answers, Promise<void>>> = {}
  /** The query of the last ask for each route. */
  queries: Record<string, string> = {}
  /** What the page sent. */
  sent: Sent[] = []
  /** What came with each press as the word of the passkey. */
  signed: unknown[] = []
  /** What the page asked for before a press. */
  challenged: Sent[] = []
  /** What the passkey signs for a press; null at home, none where nobody answers. */
  challenge: (sent: Sent) => string | null | undefined = () => null
  /** Answers a press; none where nobody does. */
  press: (sent: Sent) => Answer | Promise<Answer> = () => undefined
  /** The files the server keeps, by their sums: here `s1` for the first. */
  files = new Map<string, Buffer>()
  /** Answers a file on its way with its kind, or with the status of a refusal. */
  file: (body: Buffer) => Stored['kind'] | number | Promise<Stored['kind'] | number> = () => 'png'
  /** Whether this browser is signed in: the server shows any other the door, and answers it nothing. */
  inside = true
  /** The pass a press has to bring; what the browser holds is set as it signs in. */
  pass = 'b'.repeat(64)
  /** Answers a step at the door, with what it brings. */
  door: (step: string, body: unknown) => AtDoor | SignInStart | undefined = () => undefined
  private asked: string[] = []
  private moved = Promise.withResolvers<void>()

  constructor(readonly page: Page) {}

  /** Unfolds the buttons that a phone's head folds away. */
  async unfold() {
    const first = this.page.locator('#say button').first()
    await first.waitFor({ state: 'attached' })
    if (!(await first.isVisible())) await this.page.locator('#more').click()
  }

  /** Opens a view by its tab, or under "More" where it is not in the menu. */
  async see(name: string) {
    const tab = this.page.locator('.switch').getByRole('link', { name, exact: true })
    if (await tab.isVisible()) return tab.click()
    await this.page.locator('#more').click()
    await this.page.locator('#views').getByRole('link', { name, exact: true }).click()
  }

  async open(path = '/') {
    // WebKit asks for a picture made in the page here too.
    await this.page.route(({ protocol }) => protocol !== 'blob:', async (route) => {
      const url = new URL(route.request().url())
      if (url.origin !== 'http://page.test') return route.abort()
      if (url.pathname.startsWith('/answers/')) {
        const name = url.pathname.slice('/answers/'.length)
        this.asked.push(name)
        this.queries[name] = url.search
        if (!this.inside) return route.fulfill({ status: 403 })
        if (name === 'page.follow') {
          // The server answers at once when the caller holds other marks, else when one moves.
          const held = Object.entries(this.marks).every(([mark, at]) => url.searchParams.get(mark) === `${at}`)
          if (held) await this.moved.promise
          return route.fulfill({ json: this.marks }).catch(() => {})
        }
        const json = structuredClone(this.answers[name as keyof Answers])
        await this.held[name as keyof Answers]
        return (json ? route.fulfill({ json }) : route.fulfill({ status: 503 })).catch(() => {})
      }
      if (url.pathname === '/press') {
        if (route.request().headers()['press-pass'] !== this.pass) return route.fulfill({ status: 403 })
        const sent: Sent = route.request().postDataJSON()
        this.sent.push(sent)
        const signed = route.request().headers()['press-signed']
        this.signed.push(signed && JSON.parse(Buffer.from(signed, 'base64url').toString()))
        const json = await this.press(sent)
        return (json ? route.fulfill({ json }) : route.fulfill({ status: 503 })).catch(() => {})
      }
      if (url.pathname === '/files') {
        if (route.request().headers()['press-pass'] !== this.pass) return route.fulfill({ status: 403 })
        const body = route.request().postDataBuffer() ?? Buffer.of()
        const kind = await this.file(body)
        if (typeof kind === 'number') return route.fulfill({ status: kind })
        const sum = `s${this.files.size + 1}`
        this.files.set(sum, body)
        return route.fulfill({ json: { sum, kind, size: body.length } satisfies Stored }).catch(() => {})
      }
      if (url.pathname.startsWith('/files/')) {
        const body = this.files.get(url.pathname.slice('/files/'.length))
        return route.fulfill(body ? { body, contentType: 'image/png' } : { status: 404 })
      }
      if (url.pathname === '/press/challenge') {
        const sent: Sent = route.request().postDataJSON()
        this.challenged.push(sent)
        const json = this.challenge(sent)
        return json === undefined ? route.fulfill({ status: 503 }) : route.fulfill({ json })
      }
      if (url.pathname.startsWith('/door/') && route.request().method() === 'POST') {
        const json = this.door(url.pathname.slice('/door/'.length), route.request().postDataJSON())
        return json ? route.fulfill({ json }) : route.fulfill({ status: 502 })
      }
      const start = this.inside ? '/index.html' : '/door.html'
      const file = url.pathname === '/' ? start : url.pathname.startsWith('/door/') ? '/door.html' : url.pathname
      const read = await readFile(new URL(`..${file}`, import.meta.url))
      const body = extname(file) === '.css' ? Buffer.from(this.styled(read.toString())) : read
      this.bytes += body.length
      return route.fulfill({ body, contentType: TYPES[extname(file)] })
    })
    if (this.inside) await this.page.addInitScript((pass) => localStorage.setItem('press', pass), this.pass)
    await this.page.goto(`http://page.test${path}`)
  }

  /** Moves marks as a write in the company does. */
  move(...parts: Exclude<keyof typeof marks, 'started'>[]) {
    for (const part of parts) this.marks[part]++
    this.moved.resolve()
    this.moved = Promise.withResolvers()
  }

  /** The routes asked for since the last call, without the wait itself. */
  reads() {
    return this.asked.splice(0).filter((name) => name !== 'page.follow')
  }
}

export const test = base.extend<{ company: Company }>({
  company: async ({ page }, use) => {
    await use(new Company(page))
  },
})

/** Goes on to the next link or button. Safari on a Mac passes them over unless Option is down. */
export const tab = (page: Page) => {
  const passes = process.platform === 'darwin' && page.context().browser()?.browserType().name() === 'webkit'
  return page.keyboard.press(passes ? 'Alt+Tab' : 'Tab')
}

/** Stops the page's clock at `time`, once the read that the jump sets off by itself has its answer from `route`. */
export async function stopAt(page: Page, time: string, route: keyof Answers) {
  const read = page.waitForResponse((answer) => answer.url().includes(route))
  await page.clock.pauseAt(time)
  await read
}

/**
 * Has the browser draw nothing in 3D, for a test that reads words alone: where a processor draws, a picture takes
 * seconds, and the space moves on by a picture at a time. Runs in the page, before the space opens.
 */
export const drawNothing = () => {
  for (const draw of ['drawArrays', 'drawElements', 'drawArraysInstanced', 'drawElementsInstanced'] as const) WebGL2RenderingContext.prototype[draw] = () => {}
}

export { expect } from '@playwright/test'
