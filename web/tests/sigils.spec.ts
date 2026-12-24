import { expect, test } from './open.js'

// Break: draw a name that is not there, or leave out the lines of a sign.
test('each emblem is drawn in its own colour, and a name that is not there is none', async ({ company, page }, info) => {
  await company.open()
  const drawn = await page.evaluate(async () => {
    const { SIGILS, sigil } = await import(`${location.origin}/sigils.js`) as typeof import('../sigils.js')
    const all = Object.keys(SIGILS).map((name) => sigil(name, 32)!)
    document.body.replaceChildren(...all)
    return {
      colours: all.map((one) => [...one.querySelectorAll('g path')].map((path) => [path.getAttribute('fill'), path.getAttribute('stroke')].find((ink) => ink && ink !== 'none'))),
      wanted: Object.values(SIGILS).map(({ colour, filled, lines }) => [filled, lines].filter(Boolean).map(() => colour)),
      none: [sigil('constructor', 32), sigil('duck', 32), sigil(undefined, 32)],
    }
  })
  await page.screenshot({ path: info.outputPath('emblems.png') })
  expect(drawn.colours).toHaveLength(11)
  expect(drawn.colours).toEqual(drawn.wanted)
  expect(new Set(drawn.colours.flat()).size).toBe(11)
  expect(drawn.none).toEqual([null, null, null])
})
