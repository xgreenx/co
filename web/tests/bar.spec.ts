import { expect, test } from './open.js'

// Chromium hides its scroll bars in tests, a person's browser does not.
test.use({ launchOptions: { ignoreDefaultArgs: ['--hide-scrollbars'] }, viewport: { width: 1280, height: 720 } })

test('a member stays under the pointer while the words beside the ring grow', async ({ company, page }) => {
  // A bar that takes room, where the system would lay it over the page.
  await page.addInitScript(() => {
    const bar = new CSSStyleSheet()
    bar.replaceSync('::-webkit-scrollbar { width: 15px; }')
    document.adoptedStyleSheets = [bar]
  })
  await company.open('/#ring')
  const member = page.locator('#ring').getByRole('button', { name: 'dev-1' })
  await expect(page.locator('#read')).toContainText('Read at')
  const before = await member.boundingBox()
  await member.hover()
  await expect(page.locator('#ring .told')).toContainText('waits for you')
  expect(await page.evaluate(() => document.documentElement.scrollHeight > innerHeight)).toBe(true)
  expect(await member.boundingBox()).toEqual(before)
})
