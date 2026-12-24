// How each role is set up: the list of roles, and one of them in full.

import { el, moment, prLink, style } from './dom.js'
import { nameOf, titleOf } from './named.js'

/** @import { Parts, PromptPart, RoleReview, RoleSetup } from './answers.js' */
/** @import { ways } from './say/ways.js' */

// The style comes with the script.
await style('roles.css')

/** @param {RoleReview} review */
function asks({ asked, any_of, paths }) {
  const who = any_of.length > 1 ? `, by any of ${any_of.map(nameOf).join(', ')}` : ''
  const where = paths.map(({ repo, globs }) => `${repo}: ${globs.join(', ')}`)
  return el('li', '', `${asked}${who}`, ...where.map((line) => el('small', 'quiet', line)))
}

/** @param {PromptPart} part */
function prompt({ depth, title, text }) {
  if (text === null) return el('p', 'held quiet', 'A part that is not shown here.')
  // The role's name stands above, so its own headings begin a step lower.
  const level = /** @type {const} */ (['h3', 'h3', 'h4', 'h5', 'h6', 'h6', 'h6'])[depth] ?? 'h6'
  return el('section', '', ...(title ? [el(level, '', title)] : []), el('div', 'text', text))
}

/** @param {RoleSetup} role @param {HTMLElement} says the forms at it */
function whole(role, says) {
  const { description, model, effort, tools, skills, opens, members, reviews, changed } = role
  /** @param {string} name @param {...(Node | string)} children */
  const fact = (name, ...children) => [el('dt', '', name), el('dd', '', ...children)]
  /** @param {string[]} texts */
  const names = (texts) => texts.join(', ') || 'none'
  const held = members.map(({ name, current }) => (current === false ? `${nameOf(name)}, runs an earlier prompt` : nameOf(name)))
  return [
    el('h2', '', titleOf(role)),
    ...(description ? [el('p', '', description)] : []),
    el(
      'dl',
      '',
      ...fact('Held by', held.join('; ') || 'nobody now'),
      ...fact('Model', `${model}, ${effort} effort`),
      ...fact('Tools', names(tools)),
      ...fact('Skills', names(skills)),
      ...fact('Reviews', reviews.length ? el('ul', '', ...reviews.map(asks)) : 'none'),
      ...(opens.length ? fact('Opens', el('ul', '', ...opens.map(({ when, what }) => el('li', '', what, el('small', 'quiet', when))))) : []),
      ...fact(
        'Last change',
        ...(changed
          ? [`${moment(changed.at)}${changed.subject ? `: ${changed.subject}` : ''} `, ...(changed.pr ? [prLink(changed.pr)] : [])]
          : ['not known']),
      ),
    ),
    says,
    el('h2', '', 'Its prompt, in full'),
    ...role.prompt.map(prompt),
  ]
}

/** @param {HTMLElement} place @param {ReturnType<typeof ways>} says */
export function roles(place, says) {
  /** @type {Parts['roles']} */
  let shown
  /** What the roles were called in it. @type {Parts['look']} */
  let called
  /** @type {string | undefined} */
  let chosen
  const note = el('p', 'none quiet')
  const list = el('nav', '')
  list.ariaLabel = 'Roles'
  const article = el('article', '')
  place.append(note, list, article)

  return {
    /**
     * @param {Parts} parts
     * @param {string} [named] the role to show; the first without one
     */
    update({ roles, look }, named) {
      // A long text stays as it is, with the reader's place and what is marked in it.
      if (roles && roles === shown && look === called && named === chosen) return
      const fresh = named !== chosen
      shown = roles
      called = look
      chosen = named
      const all = roles?.roles ?? []
      const role = named ? all.find(({ id }) => id === named) : all[0]
      const unread = roles?.unread ?? 0
      note.textContent = !roles
        ? roles === null
          ? 'The roles have no answer now.'
          : 'Reading the roles…'
        : unread
          ? `${unread} ${unread === 1 ? 'role' : 'roles'} could not be read.`
          : all.length
            ? ''
            : 'No role is shown.'
      // The list is built anew, and the keyboard stays at the role it was at.
      const at = list.contains(document.activeElement) ? document.activeElement?.getAttribute('href') : null
      list.replaceChildren(
        ...all.map((one) => {
          const { id, members } = one
          const title = titleOf(one)
          const link = el('a', '', title, el('small', 'quiet', `${members.length}`))
          link.href = `#roles/${id}`
          link.ariaLabel = `${title}, held by ${members.length}`
          link.ariaCurrent = id === role?.id ? 'true' : null
          return link
        }),
      )
      for (const link of list.querySelectorAll('a')) if (link.getAttribute('href') === at) link.focus({ preventScroll: true })
      article.replaceChildren(...(role ? whole(role, says.role(role)) : all.length ? [el('p', 'quiet', 'There is no such role.')] : []))
      // It fills the window, so 'nearest' alone would leave the reader in its middle.
      if (fresh && named) article.scrollIntoView({ block: article.getBoundingClientRect().top < 0 ? 'start' : 'nearest' })
    },
  }
}
