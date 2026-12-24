import { expect } from '@playwright/test'
import { test } from './open.js'

test('the button at the edge leads from one waiting task to the next until nothing waits', async ({ company, page }, info) => {
  company.press = (sent) => {
    if (sent.send === 'ask') return { ask: { sentence: 'as asked', mark: 'c4' } }
    if (sent.send === 'word') return { said: { id: 'W-0001', sentence: 'as asked', undoable: false } }
  }
  if (info.project.name === 'android') await page.setViewportSize({ width: 390, height: 844 })
  await company.open()
  const edge = page.getByRole('button', { name: /wait(s)? for you: open/ })
  await expect(edge).toBeVisible()
  await page.waitForTimeout(800)
  await page.screenshot({ path: info.outputPath('1-edge.png') })
  await edge.click()
  const card = page.getByRole('dialog')
  const bar = card.getByRole('navigation', { name: 'What waits for you' })
  await expect(bar).toContainText('1 of ')
  await page.waitForTimeout(500)
  await page.screenshot({ path: info.outputPath('2-card.png') })
  await bar.getByRole('button', { name: 'The next one' }).click()
  await expect(bar).toContainText('2 of ')
  await page.waitForTimeout(700)
  await page.screenshot({ path: info.outputPath('3-next.png') })
  // Nothing of the sample waits any more: the card makes room.
  company.answers['page.waits'] = { ...company.answers['page.waits']!, items: [], blockers: [] }
  company.move('waits')
  await expect(bar).toContainText('Done')
  await expect(card).toContainText('Nothing waits for you.')
  await page.waitForTimeout(500)
  await page.screenshot({ path: info.outputPath('4-nothing.png') })
  await card.getByRole('button', { name: 'Close' }).click()
  await expect(card).toBeHidden()
  await expect(edge).toBeHidden()
})
