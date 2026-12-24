// How solid the glass of every card is: the owner's choice, kept in this browser.

import { el } from './dom.js'

const KEY = 'glass'
/** Rather clear, until he chooses. */
const FIRST = 20

/** From 0, clear, to 100, solid. */
function kept() {
  const text = localStorage.getItem(KEY)
  const share = text === null ? FIRST : Number(text)
  return share >= 0 && share <= 100 ? share : FIRST
}

/** @param {number} share */
const apply = (share) => document.documentElement.style.setProperty('--firm', `${share / 100}`)

/** The slider, with the words at its ends. */
export function slider() {
  const share = kept()
  apply(share)
  const field = el('input', '')
  Object.assign(field, { type: 'range', min: '0', max: '100', value: `${share}`, ariaLabel: 'How solid the glass is' })
  field.addEventListener('input', () => apply(field.valueAsNumber))
  field.addEventListener('change', () => localStorage.setItem(KEY, field.value))
  return el('div', 'firm glass', el('small', '', 'Clear'), field, el('small', '', 'Solid'))
}
