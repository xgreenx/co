import type { Moved, OpenAsk } from '../answers.js'
import { expect, test } from './open.js'

const line = (kind: string) => `#ring .line.${kind}`

test('the ring shows who waits for whom, and a member tells what it waits for', async ({ company, page }, info) => {
  await page.addInitScript(() => {
    const seen: string[] = ((window as any).seen = [])
    const note = (what: string) => {
      const seat = [...document.querySelectorAll('#ring .seat')].find((one) => one.textContent === 'dev-1')
      const at = seat?.getBoundingClientRect()
      const now = [what, at?.x, at?.y, at?.width, document.documentElement.clientWidth, document.documentElement.scrollHeight, document.querySelector('header')?.clientHeight, document.querySelector('#read')?.textContent].join(' ')
      if (what !== 'frame' || !seen.at(-1)?.endsWith(now)) seen.push(`${Math.round(performance.now())} ${now}`)
    }
    const look = () => { note('frame'); requestAnimationFrame(look) }
    requestAnimationFrame(look)
    for (const kind of ['pointerover', 'pointerdown', 'pointerup', 'click']) addEventListener(kind, (event) => note(`${kind}:${(event.target as Element).className || (event.target as Element).tagName}:${(event as PointerEvent).clientX},${(event as PointerEvent).clientY}`), true)
  })
  const question = page.waitForRequest(/msg\.traffic/)
  await company.open('/#ring')
  // The daemon reads this form of a moment alone.
  expect(new URL((await question).url()).searchParams.get('since')).toMatch(/^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\+00:00$/)
  const ring = page.getByRole('region', { name: 'Interactions' })
  await expect(ring.locator('.owner')).toHaveText('5You')
  await expect(ring.locator('.legend')).toContainText('1 member waits for your answer')
  await expect(ring.locator('.legend')).toContainText('1 question waits')
  await expect(ring.locator('.legend')).toContainText('1 review waits')
  await expect(ring.locator('.legend')).toContainText('4 messages')
  await expect(ring.locator('.legend')).toContainText('1 older or parked question is not drawn')
  for (const [kind, count] of [['you', 1], ['asks', 1], ['review', 1], ['wrote', 1]] as const) {
    await expect(page.locator(line(kind))).toHaveCount(count)
  }

  const member = ring.getByRole('button', { name: 'dev-1' })
  await member.click()
  await page.waitForTimeout(300)
  const lost = (await member.getAttribute('aria-pressed')) !== 'true'
  console.log(`SEEN ${lost ? 'LOST' : 'kept'} ${JSON.stringify(await page.evaluate(() => (window as any).seen.slice(-14)))}`)
  await expect(member).toHaveAttribute('aria-pressed', 'true')
  await expect(ring.locator('.told')).toContainText('waits for you')
  await expect(ring.locator('.told')).toContainText('waits for a review by rev-1')
  await expect(ring.locator('.told')).toContainText('owes dev-2 an answer')
  await expect(ring.locator('.told')).toContainText('2 messages with rev-1')
  await page.screenshot({ path: info.outputPath('ring.png') })
  await ring.getByRole('button', { name: 'Garden shop' }).click()
  await expect(page.getByRole('dialog', { name: 'Garden shop' })).toBeVisible()
})

test('a new message is read alone, and the member pressed stays', async ({ company, page }) => {
  await company.open('/#ring')
  const member = page.getByRole('button', { name: 'dev-2' })
  await member.click()
  await expect(page.locator('#read')).toContainText('Read at')
  company.reads()
  const { asks, messages } = company.answers['msg.traffic']!
  asks.splice(1, 1)
  messages.push({ id: 'M-000015', at: '2026-05-04T10:20:00Z', from: 'dev-1', to: ['dev-2'], kind: 'answer', re: 'M-000014', task: 'T-0004' })
  company.move('mail')
  // One light runs along the line between the two, and leaves.
  await expect(page.locator('#ring .sent')).toHaveCount(1)
  await expect(page.locator('#ring .sent')).toHaveCount(0)
  await expect(page.locator('#ring .legend')).toContainText('5 messages')
  await expect(page.locator(line('asks'))).toHaveCount(0)
  await expect(member).toHaveAttribute('aria-pressed', 'true')
  await expect(member).toBeFocused()
  expect(company.reads()).toEqual(['msg.traffic'])
})

test('the names of a big company never meet and never leave the page', async ({ company, page }, info) => {
  const names = Array.from({ length: 27 }, (_, i) => `${['developer', 'reviewer', 'lead'][i % 3]}-${i + 1}`)
  names[13] = 'the-developer-with-a-very-long-name-14'
  company.answers['page.members'] = {
    members: names.map((name, i) => ({ name, role: 'member', state: i % 4 ? 'working' : 'idle', since: '2026-05-04T10:00:00Z' })),
  }
  const at = '2026-05-04T10:20:00Z'
  const messages: Moved[] = Array.from({ length: 90 }, (_, i) => ({
    id: `M-${i}`, at, from: names[(i * 7) % 20], to: [names[(i * i + 3) % 20]], kind: 'ask', re: null, task: null,
  }))
  const asks: OpenAsk[] = messages.filter((_, i) => i % 4 === 0).map(({ id, from, to }, i) => ({
    id, since: at, from, to: to[0], read: null, review: i % 3 === 0, state: 'waiting', task: null,
  }))
  company.answers['msg.traffic'] = { asks, messages, more: false }
  await company.open('/#ring')
  await expect(page.locator('.seat')).toHaveCount(28)
  const met = await page.locator('.seat span, .owner').evaluateAll((all) => {
    const boxes = all.map((one) => one.getBoundingClientRect())
    const out = boxes.filter(({ left, right }) => left < 0 || right > innerWidth).length
    const pairs = boxes.flatMap((a, i) => boxes.slice(i + 1).filter((b) => a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom))
    return { out, meet: pairs.length }
  })
  expect(met).toEqual({ out: 0, meet: 0 })
  expect(await page.evaluate(() => document.documentElement.scrollWidth > innerWidth)).toBe(false)
  await page.screenshot({ path: info.outputPath('ring-big.png'), fullPage: true })
})

test('no name stays once what may be shown has changed', async ({ company, page }) => {
  await company.open('/#ring')
  await page.getByRole('button', { name: 'rev-1' }).click()
  company.answers = {}
  company.move('unnamed')
  await expect(page.getByText('The members have no answer now.')).toBeVisible()
  await expect(page.getByText('rev-1')).toHaveCount(0)
})

test('an answer that changes nothing of a member leaves the focus in what it tells', async ({ company, page }) => {
  await company.open('/#ring')
  await page.getByRole('button', { name: 'dev-1' }).click()
  const task = page.locator('#ring .told').getByRole('button', { name: 'Garden shop' })
  await task.focus()
  await expect(page.locator('#read')).toContainText('Read at')
  company.answers['msg.traffic']!.messages.push({ id: 'M-000016', at: '2026-05-04T10:21:00Z', from: 'rev-1', to: ['dev-2'], kind: 'ask', re: null, task: null })
  company.move('mail')
  await expect(page.locator('#ring .legend')).toContainText('5 messages')
  await expect(task).toBeFocused()
})
