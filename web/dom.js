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

/** Loads the style of a script that the page starts without. @param {string} href @returns {Promise<void>} */
export const style = (href) =>
  new Promise((done, failed) => {
    const sheet = el('link', '')
    sheet.rel = 'stylesheet'
    sheet.href = href
    sheet.addEventListener('load', () => done())
    sheet.addEventListener('error', failed)
    document.head.append(sheet)
  })

/**
 * Draws a place anew. The keyboard stays at the button or link with the same words; where that is gone it goes to one
 * that starts nothing by itself, since the next key may fall on it.
 * @param {Element} place @param {() => void} draw @param {(had: Element) => HTMLElement | null} calm
 */
function redraw(place, draw, calm) {
  const had = place.contains(document.activeElement) && document.activeElement !== place ? document.activeElement : null
  draw()
  if (!had) return
  const same = [...place.querySelectorAll(had.localName)].find((one) => one.textContent === had.textContent)
  ;(same instanceof HTMLElement ? same : calm(had))?.focus({ preventScroll: true })
}

/** How often a place of the page went from one thing to another. */
let turned = 0
/** The turn at which each body was last drawn. @type {WeakMap<HTMLElement, number>} */
const drawnAt = new WeakMap()

/** Tells `swap` that a place shows another thing from now on, whose buttons may have the words of the last one's. */
export function another() {
  turned++
}

/**
 * Puts what `fresh` holds into `body`. The same words stay as they are: a press that began on a button ends on it. So a
 * button whose words don't say what it acts on carries that in its `dataset`, or `another` is called. The press button
 * keeps the keyboard when its words change: it takes no held key.
 * @param {HTMLElement} body whose own class and state count for nothing
 * @param {HTMLElement} fresh
 * @param {HTMLElement | null} [calm] what gets the keyboard where nothing is like the one that had it
 */
export function swap(body, fresh, calm = null) {
  const [had, has] = [body.childNodes, fresh.childNodes]
  const here = drawnAt.get(body) === turned
  drawnAt.set(body, turned)
  if (here && had.length === has.length && [...has].every((one, i) => one.isEqualNode(had[i]))) return
  redraw(body, () => body.replaceChildren(...fresh.childNodes), (had) => (had.matches('.press') ? body.querySelector('button.press') : null) ?? calm)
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

/** @param {Pick<TaskPr, 'owner' | 'repo' | 'number'>} pr @param {string} [title] what it is called */
export function prLink({ owner, repo, number }, title) {
  const path = `${encodeURIComponent(owner)}/${encodeURIComponent(repo)}/pull/${number}`
  return away(GITHUB + path, title ?? `Pull request ${number} of ${repo}`)
}

/** @param {Pick<TaskPr, 'owner' | 'repo'>} pr @param {string} commit */
export const commitLink = ({ owner, repo }, commit) =>
  away(`${GITHUB}${encodeURIComponent(owner)}/${encodeURIComponent(repo)}/commit/${commit}`, commit.slice(0, 7))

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
  return [el('p', '', button, el('span', 'quiet', 'on GitHub'))]
}

/** Takes the first press of a key that acts and none of its repeats. @param {KeyboardEvent} event */
export function once(event) {
  if (event.repeat && (event.key === 'Enter' || event.key === ' ')) event.preventDefault()
}

/** How long a button takes no press once it does something else: a tap was meant for what stood there before, ms. */
export const SETTLES = 500

/** Since when each place shows what it shows, by the page's own clock. @typedef {Map<number, { what: string, since: number }>} Shows */

/** Notes that `what` stands at a place now; what stands there first has stood long enough. @param {Shows} shows @param {number} place @param {string} what */
export function stands(shows, place, what) {
  const last = shows.get(place)
  if (last?.what !== what) shows.set(place, { what, since: last ? performance.now() : -Infinity })
}

/** Whether what stands at a place has stood long enough to be pressed. @param {Shows} shows @param {number} place */
export const takes = (shows, place) => performance.now() - (shows.get(place)?.since ?? -Infinity) >= SETTLES
