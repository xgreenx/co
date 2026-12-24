import { expect, test } from './open.js'

// Break: draw a name that is not there, or leave out the lines of a sign.
test('each emblem is drawn whole on a plate of its own colour, and a name that is not there is none', async ({ company, page }, info) => {
  await company.open()
  const drawn = await page.evaluate(async () => {
    const { SIGILS, sigil } = await import(`${location.origin}/sigils.js`) as typeof import('../sigils.js')
    const all = Object.keys(SIGILS).map((name) => sigil(name, 32)!)
    document.body.replaceChildren(...all)
    const paths = (one: Element) => [...one.querySelectorAll('path')].map((path) => path.getAttribute('d'))
    return {
      plates: all.map((one) => one.querySelector('path')!.getAttribute('fill')),
      signs: all.map((one) => paths(one).slice(1)),
      wanted: Object.values(SIGILS).map(({ filled, lines }) => [filled, lines].filter(Boolean)),
      none: [sigil('constructor', 32), sigil('duck', 32), sigil(undefined, 32)],
    }
  })
  await page.screenshot({ path: info.outputPath('emblems.png') })
  expect(new Set(drawn.plates).size).toBe(11)
  expect(drawn.signs).toEqual(drawn.wanted)
  expect(drawn.none).toEqual([null, null, null])
})
