import { expect, test } from './open.js'

test.use({ timezoneId: 'Asia/Tokyo' })

test('a sentence stands under the day its time is of', async ({ company, page }) => {
  await page.clock.setFixedTime('2026-05-06T03:00:00Z')
  company.answers['page.talk'] = {
    entries: [
      { place: 'b', day: '2026-05-04', at: '2026-05-04T23:30:00Z', kind: 'said', text: 'Late', settled: [] },
      { place: 'a', day: '2026-05-04', at: '2026-05-04T03:00:00Z', kind: 'said', text: 'Noon', settled: [] },
    ],
    next: null,
    hidden: 0,
  }
  await company.open('/#talk/T-0001')
  await expect(page.locator('#talk li')).toHaveCount(2)
  await expect(page.locator('#talk .log h3')).toHaveText(['4 May', '5 May'])
})

test('a redraw leaves the keyboard on Earlier', async ({ company, page }) => {
  company.answers['page.talk']!.next = 'b'
  await company.open('/#talk/T-0001')
  const earlier = page.getByRole('button', { name: 'Earlier' })
  await earlier.focus()
  company.answers['page.talk']!.entries.unshift({ place: 'z', day: '2026-05-04', at: null, kind: 'said', text: 'New', settled: [] })
  company.move('mail')
  await expect(page.locator('#talk li')).toHaveCount(6)
  await expect(earlier).toBeFocused()
})
