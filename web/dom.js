// Elements and words that every view uses. Text enters the page as text, never as markup.

/** @import { PrLink } from './answers.js' */

/**
 * @template {keyof HTMLElementTagNameMap} K
 * @param {K} tag
 * @param {string} className
 * @param {...(Node | string)} children
 * @returns {HTMLElementTagNameMap[K]}
 */
export function el(tag, className, ...children) {
  const made = document.createElement(tag)
  if (className) made.className = className
  made.append(...children)
  return made
}

const clockTime = new Intl.DateTimeFormat('en-GB', { hour: '2-digit', minute: '2-digit' })
const dayMonth = new Intl.DateTimeFormat('en-GB', { day: 'numeric', month: 'short' })

/** @param {Date} at */
export const clock = (at) => clockTime.format(at)

/** @param {string} at */
export const day = (at) => dayMonth.format(new Date(at))

/** @param {PrLink} pr */
export function prLink({ owner, repo, number }) {
  const link = el('a', '', `Pull request ${number} of ${repo}`)
  link.href = `https://github.com/${encodeURIComponent(owner)}/${encodeURIComponent(repo)}/pull/${number}`
  link.target = '_blank'
  link.rel = 'noreferrer'
  return link
}
