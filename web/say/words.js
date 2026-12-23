// A text with the characters in sight that show nothing themselves, and a moment as the daemon reads it.

import { el } from '../dom.js'

/** One that hides, joins, fills or turns the text around it, or steers a screen; a line's end and a tab show themselves. */
const UNSEEN = /((?![\n\t])[\p{Cc}\p{Default_Ignorable_Code_Point}\ufff9-\ufffb])/u

/** The text with a mark in the place of each character that shows nothing itself. @param {string} text */
export const inSight = (text) =>
  text
    .split(UNSEEN)
    .filter((part) => part)
    .map((part) =>
      UNSEEN.test(part)
        ? el('mark', '', `U+${/** @type {number} */ (part.codePointAt(0)).toString(16).toUpperCase().padStart(4, '0')}`)
        : part,
    )

/** A moment as the daemon reads it: to the second, with the offset of this clock. @param {Date} at */
export function stamp(at) {
  const two = (/** @type {number} */ n) => `${Math.trunc(Math.abs(n))}`.padStart(2, '0')
  const east = -at.getTimezoneOffset()
  const date = `${at.getFullYear()}-${two(at.getMonth() + 1)}-${two(at.getDate())}`
  const time = `${two(at.getHours())}:${two(at.getMinutes())}:${two(at.getSeconds())}`
  return `${date}T${time}${east < 0 ? '-' : '+'}${two(east / 60)}:${two(east % 60)}`
}
