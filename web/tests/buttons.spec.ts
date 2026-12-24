import { drawNothing, expect, test } from './open.js'

/** Each view, and the chat over a card, with how many buttons show there. */
const PLACES: [string, number][] = [
  ['', 7],
  ['#waits', 7],
  ['#missed', 3],
  ['#priorities', 3],
  ['#merges', 4],
  ['#runs', 3],
  ['#wishes', 8],
  ['#versions', 3],
  ['#notes', 3],
  ['#roles', 6],
  ['#disk', 5],
  ['#task/T-0001', 17],
]

/** Each button on the page that shows, as it is while nobody points at it. Runs in the page. */
const atRest = () => {
  const canvas = Object.assign(document.createElement('canvas'), { width: 1, height: 1 })
  const pen = canvas.getContext('2d', { willReadFrequently: true })!
  /** A colour as light, 0 to 1, and how much of it covers what lies behind. */
  const read = (colour: string) => {
    pen.clearRect(0, 0, 1, 1)
    pen.fillStyle = colour
    pen.fillRect(0, 0, 1, 1)
    const [r, g, b, cover] = pen.getImageData(0, 0, 1, 1).data
    const [long, middle, short] = [r, g, b].map((part) => ((part / 255 + 0.055) / 1.055) ** 2.4)
    return { light: 0.2126 * long + 0.7152 * middle + 0.0722 * short, cover: cover / 255 }
  }
  return [...document.querySelectorAll<HTMLElement>('.button:enabled')]
    .filter((one) => one.checkVisibility({ visibilityProperty: true, opacityProperty: true }) && one.getBoundingClientRect().width > 0)
    .map((one) => {
      const style = getComputedStyle(one)
      const [fill, words] = [read(style.backgroundColor), read(style.color)]
      const drawn = [
        parseFloat(style.borderTopWidth) >= 1 ? read(style.borderTopColor).cover : 0,
        style.boxShadow === 'none' ? 0 : read(style.boxShadow.match(/^(?:color|rgba?)\([^)]*\)/)?.[0] ?? '#0000').cover,
      ]
      const [low, high] = [fill.light, words.light].sort((a, b) => a - b)
      return {
        name: one.innerText || one.title || one.className,
        link: style.textDecorationLine === 'underline',
        advised: one.matches('.advise:enabled'),
        fill: fill.cover,
        edge: Math.max(...drawn),
        contrast: (high + 0.05) / (low + 0.05),
      }
    })
}

for (const colorScheme of ['light', 'dark'] as const)
  /** Breaks: give a colour of `look.css` by `light-dark()`; or take the edge from `.button`. */
  test(`each button is seen at rest in the ${colorScheme} look, in a Safari without light-dark() too`, async ({ company, page, isMobile }, info) => {
    test.skip(isMobile, 'the same colours, and fewer buttons')
    test.setTimeout(90_000)
    await page.addInitScript(drawNothing)
    await page.emulateMedia({ colorScheme })
    company.styled = (css) => css.replaceAll('light-dark(', 'unknown(')
    for (const [place, count] of PLACES) {
      await page.goto('about:blank')
      await company.open(`/${place}`)
      if (place.startsWith('#task')) await page.getByRole('button', { name: /^Chat/ }).click()
      await expect.poll(async () => (await page.evaluate(atRest)).length, `buttons at ${place || 'the first view'}`).toBe(count)
      const all = await page.evaluate(atRest)
      const unseen = all.filter(({ link, advised, fill, edge, contrast }) => (advised ? fill < 1 || contrast < 4.5 : !link && (fill >= 1 || edge < 0.25)))
      expect.soft(unseen, place || 'the first view').toEqual([])
      if (place === '#waits') expect(all.filter(({ advised }) => advised), 'answers we advise').not.toEqual([])
      await page.screenshot({ path: info.outputPath(`${place.replace(/\W/g, '') || 'first'}.png`) })
    }
  })
