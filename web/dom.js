// Elements and words that every view uses. Text enters the page as text, never as markup.

/** @import { Task, TaskPr } from './answers.js' */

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

/** @param {string} at a moment, or a day alone, which is the same day everywhere */
export const day = (at) => dayMonth.format(new Date(at.includes('T') ? at : `${at}T00:00`))

/** The time of a moment, with its day unless that is today. @param {string} at */
export function moment(at) {
  const then = new Date(at)
  const today = then.toDateString() === new Date().toDateString()
  return today ? clock(then) : `${dayMonth.format(then)}, ${clock(then)}`
}

/** What somebody waits for: a moment, or words. @param {string} until */
export const term = (until) => (/^\d{4}-\d\d-\d\dT/.test(until) ? `until ${moment(until)}` : `for ${until}`)

/** The start of every address outside the page that it links. */
const GITHUB = 'https://github.com/'

/**
 * @param {string} href
 * @param {string} words
 */
function away(href, words) {
  const link = el('a', '', words)
  link.href = href
  link.target = '_blank'
  link.rel = 'noreferrer'
  return link
}

/** @param {Pick<TaskPr, 'owner' | 'repo' | 'number'>} pr */
export function prLink({ owner, repo, number }) {
  const path = `${encodeURIComponent(owner)}/${encodeURIComponent(repo)}/pull/${number}`
  return away(GITHUB + path, `Pull request ${number} of ${repo}`)
}

/** An address on GitHub in a text, without the marks that close a quote, a bracket or a sentence behind it. */
const ADDRESS = /(https:\/\/github\.com\/[^\s,;()[\]<>"'`*“”‘’]*[^\s,;()[\]<>"'`*“”‘’.:!?])/

/**
 * What a task is called; its id when its title may not be shown.
 * @param {Pick<Task, 'id' | 'title'>} task
 */
export const called = (task) => task.title ?? task.id

/**
 * A text with each address on GitHub in it as a link; any other address stays text. The link's words are the address,
 * since a member wrote it: the owner sees whose repository it opens. One that the browser would read as another
 * address, by `..` in it, stays text.
 * @param {string} text
 */
export function linked(text) {
  return text
    .split(ADDRESS)
    .map((part, i) => (i % 2 && new URL(part).href === part ? away(part, part.slice(GITHUB.length)) : part))
}

/**
 * The way to a page on GitHub; none for any other address.
 * @param {string} address
 * @param {string} [words]
 */
export const onGitHub = (address, words = 'Open it on GitHub') =>
  address.startsWith(GITHUB) ? [el('p', '', away(address, words))] : []

/** The name of a page on GitHub: a pull request by its repository and number. @param {string} address */
export const short = (address) => address.slice(GITHUB.length).replace(/^([^/]+\/[^/]+)\/pull\/(\d+)$/, '$1#$2')

/**
 * The button for what ends a question: a merge, or a run that waits for a yes. It opens it on GitHub.
 * @param {string} address
 */
export function ending(address) {
  if (!address.startsWith(GITHUB)) return []
  const path = address.slice(GITHUB.length)
  const button = away(address, `${path.split('/')[2] === 'pull' ? 'Merge' : 'Open'} ${path}`)
  button.className = 'button go'
  return [el('p', '', button, el('span', 'quiet', ' on GitHub'))]
}

/** Takes the first press of a key that acts and none of its repeats. @param {KeyboardEvent} event */
export function once(event) {
  if (event.repeat && (event.key === 'Enter' || event.key === ' ')) event.preventDefault()
}

/**
 * Puts what `fresh` holds into `body`. The same words stay as they are, and with them the focus on a link.
 * @param {HTMLElement} body
 * @param {HTMLElement} fresh an element of the same kind
 * @param {HTMLElement | null} [other] what gets the focus where nothing is like the one that had it
 */
export function swap(body, fresh, other) {
  if (fresh.isEqualNode(body)) return
  const focused = body.contains(document.activeElement) ? document.activeElement : null
  body.replaceChildren(...fresh.childNodes)
  if (focused) (like(focused, body) ?? other)?.focus({ preventScroll: true })
}

/**
 * What takes the focus from one drawn before: a button for a button, and the same link for a link. A link never gives
 * it to the button, which the space bar would press.
 * @param {Element} before
 * @param {HTMLElement} body
 * @returns {HTMLElement | null | undefined}
 */
function like(before, body) {
  if (before instanceof HTMLButtonElement) return body.querySelector('button')
  if (!(before instanceof HTMLAnchorElement)) return undefined
  return [...body.querySelectorAll('a')].find((one) => one.href === before.href && one.textContent === before.textContent)
}
