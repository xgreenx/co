// What stands under "More": the views that are not in the menu, and the choice of those that are, with their order.

import { el } from './dom.js'

/** @param {HTMLElement} tab */
const wordsOf = (tab) => tab.textContent ?? ''

/** @typedef {{ name: string, tab: HTMLElement }} Entry a view, and its link in the menu */

/**
 * @param {HTMLElement} place
 * @param {Entry[]} all
 * @param {string[]} first the menu as it came
 * @param {string[]} names the views in the menu, in their order
 * @param {(names: string[]) => void} chosen puts them there
 */
export function menu(place, all, first, names, chosen) {
  let changing = false

  /** @param {string[]} next */
  function choose(next) {
    names = next
    try {
      if (next === first) localStorage.removeItem('menu')
      else localStorage.setItem('menu', JSON.stringify(next))
    } catch {
      // It holds until the page is left.
    }
    chosen(next)
  }

  /** @param {string} words @param {string} says @param {() => void} does @param {boolean} [off] */
  function press(words, says, does, off = false) {
    const button = el('button', 'button', words)
    button.type = 'button'
    button.ariaLabel = says
    button.disabled = off
    button.addEventListener('click', () => {
      does()
      draw()
      // The keyboard stays at the button it pressed; at the first one where that is gone or off.
      const buttons = [...place.querySelectorAll('button')]
      const next = buttons.find((one) => one.ariaLabel === says && !one.disabled) ?? buttons[0]
      next?.focus()
    })
    return button
  }

  /** @param {Entry} entry */
  function link({ tab }) {
    const made = el('a', '', wordsOf(tab))
    made.href = tab.getAttribute('href') ?? ''
    made.addEventListener('click', () => place.parentElement?.hidePopover())
    return made
  }

  function draw() {
    const here = names.flatMap((name) => all.find((one) => one.name === name) ?? [])
    const others = all.filter(({ name }) => !names.includes(name))
    /** @param {number} from @param {number} to */
    const move = (from, to) => choose(names.toSpliced(from, 1).toSpliced(to, 0, ...names.slice(from, from + 1)))
    const rows = here.map(({ name, tab }, n) => {
      const words = wordsOf(tab)
      return el('li', '', el('span', '', words),
        press('↑', `Move ${words} up`, () => move(n, n - 1), !n),
        press('↓', `Move ${words} down`, () => move(n, n + 1), n === here.length - 1),
        press('Take out', `Take ${words} out`, () => choose(names.filter((one) => one !== name)), here.length === 1))
    })
    const more = others.map((one) =>
      el('li', '', link(one), ...(changing ? [press('Add', `Add ${wordsOf(one.tab)}`, () => choose([...names, one.name]))] : [])))
    const says = changing ? 'Done' : 'Change the menu'
    place.replaceChildren(
      el('div', 'top', el('h2', '', changing ? 'In the menu' : 'More views'), press(says, says, () => { changing = !changing })),
      ...(changing ? [el('ol', '', ...rows)] : []),
      ...(changing && others.length ? [el('h2', '', 'Not in the menu')] : []),
      ...(others.length ? [el('ul', '', ...more)] : []),
      ...(changing && names !== first ? [press('Put it back as it was', 'Put it back as it was', () => choose(first))] : []),
    )
  }
  draw()

  return {
    /** The panel opens with the views alone. */
    opens() {
      changing = false
      draw()
    },
  }
}
