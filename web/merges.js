// Whether complete requests merge by themselves, with the button that turns it on or off, the requests on hold and what
// merged by itself lately.

import { commitLink, el, linked, moment, once, prLink, swap } from './dom.js'
import { nameOf } from './named.js'

/** @import { HeldRequest, MergedRequest, Merges, MergeTitles, Parts, Refused, Switching, Switched } from './answers.js' */

const lists = new Intl.ListFormat('en-GB')

/** @param {Merges} merges */
const isOn = ({ switched }) => switched?.to === 'on'

/** Who switched it last, and when. @param {NonNullable<Merges['switched']>} switched */
function last({ to, by, at }) {
  const when = moment(at)
  if (by === 'owner') return [`You turned it ${to}, ${when}.`]
  if ('member' in by) return [`${by.member ? nameOf(by.member) : 'A member'} turned it ${to}, ${when}.`]
  const which = by.co ? prLink(by.co) : 'one that is kept off this page'
  return [`co turned it ${to} itself, ${when}: a merge didn’t end as it was started, `, which, '.']
}

/** @param {Merges['repos']} repos */
function reach(repos) {
  if (!repos) return 'Which repositories it works for can’t be read now.'
  return repos.length ? `It works for ${lists.format(repos)}.` : 'No repository is set up for it.'
}

/** @param {Merges} merges */
function head(merges) {
  const { switched, repos } = merges
  return [
    el('h2', '', isOn(merges) ? 'Complete requests merge by themselves' : 'Requests don’t merge by themselves'),
    ...(isOn(merges) ? [el('p', 'quiet', 'Checks passed, every review in, nothing on hold.')] : []),
    el('p', 'quiet', reach(repos)),
    el('p', 'quiet', ...(switched ? last(switched) : ['Somebody merges each one.'])),
  ]
}

/** Which request it is, where its title stands in place of that. @param {HeldRequest['pr']} pr */
const which = ({ repo, number }) => `${number} of ${repo}`

/** @param {HeldRequest} held @param {string} [title] */
const line = ({ pr, by, since, reason }, title) =>
  el(
    'li',
    '',
    el('strong', '', prLink(pr, title)),
    el('p', '', ...linked(reason ?? 'The reason is kept off this page; ask in the chat.')),
    el('p', 'quiet', `${title ? `${which(pr)}, held` : 'Held'} by ${by ? nameOf(by) : 'a member'} since ${moment(since)}`),
  )

/** How it ended. @param {MergedRequest} merged */
function ended({ pr, at, end, commit }) {
  const when = moment(at)
  if (end === 'started') return [`Started ${when}; its end isn’t known yet.`]
  if ('merged' in end) {
    const by = end.merged ? ` by ${end.merged}` : ''
    return [`Merged ${when}${by}`, ...(commit ? [' as ', commitLink(pr, commit)] : []), '.']
  }
  const [said, why] = 'not_merged' in end ? ['Didn’t merge', end.not_merged] : ['Nobody can tell whether it merged', end.untold]
  return [`${said}, ${when}: `, ...linked(`${why?.replace(/\.$/, '') ?? 'the reason is kept off this page'}.`)]
}

/** @param {MergedRequest} merged @param {string} [title] */
function outcome(merged, title) {
  const by = merged.approved.length ? [`approved by ${lists.format(merged.approved.map(nameOf))}`] : []
  const said = [...(title ? [which(merged.pr)] : []), ...by].join(', ')
  return el(
    'li',
    '',
    el('strong', '', prLink(merged.pr, title)),
    el('p', '', ...ended(merged)),
    ...(said ? [el('p', 'quiet', said.charAt(0).toUpperCase() + said.slice(1))] : []),
  )
}

/**
 * @param {HTMLElement} place
 * @param {(to: Switching['switch']) => Promise<Switched | Refused>} press
 * @param {() => void} expect gets ready for a press that turns it on
 */
export function merges(place, press, expect) {
  const body = el('div', '')
  place.append(body)
  let busy = false
  let note = ''
  /** @type {Merges | null | undefined} */
  let now
  /** The last titles that came: a read that fails takes none away, and the page forgets them with all it read. @type {MergeTitles['titles']} */
  let titles = []

  /** @param {HeldRequest['pr']} pr */
  const titleOf = ({ owner, repo, number }) =>
    titles.find(({ pr }) => pr.number === number && pr.repo === repo && pr.owner === owner)?.title

  /** @param {Switching['switch']} to */
  async function send(to) {
    busy = true
    note = ''
    draw()
    try {
      const answer = await press(to)
      if ('refused' in answer) note = `Nothing changed: ${answer.refused}`
    } catch {
      note = 'No answer came. Whether it was heard shows here soon.'
    }
    busy = false
    draw()
  }

  /** @param {Merges} merges */
  function button(merges) {
    const on = isOn(merges)
    if (!on && !merges.repos?.length) return []
    if (!on) expect()
    const made = el('button', on ? 'button' : 'button advise', on ? 'Turn it off' : 'Turn it on')
    made.type = 'button'
    made.id = 'self-merge'
    made.disabled = busy
    made.addEventListener('keydown', once)
    made.addEventListener('click', ({ detail }) => detail < 2 && void send(on ? 'off' : 'on'))
    return [el('p', 'buttons', made)]
  }

  function drawn() {
    if (now === undefined) return [el('p', 'none quiet', 'Reading the merges…')]
    if (now === null) return [el('p', 'none quiet', 'The merges have no answer now.')]
    const { holds, hidden, merged, merged_days, merged_more: more, merged_hidden: unseen } = now
    const all = holds.length + hidden
    return [
      ...head(now),
      ...button(now),
      ...(note ? [el('p', 'late', note)] : []),
      el('h2', '', all ? `On hold: ${all}` : 'Nothing is on hold'),
      ...(holds.length ? [el('ul', '', ...holds.map((held) => line(held, titleOf(held.pr))))] : []),
      ...(hidden ? [el('p', 'quiet', `${hidden} of them kept off this page; ask in the chat.`)] : []),
      ...(merged.length || unseen ? [el('h2', '', `Merges by itself, last ${merged_days} days`)] : []),
      ...(merged.length ? [el('ul', '', ...merged.map((one) => outcome(one, titleOf(one.pr))))] : []),
      ...(more ? [el('p', 'quiet', `${more} more merged; ask in the chat.`)] : []),
      ...(unseen ? [el('p', 'quiet', `${unseen} more kept off this page; ask in the chat.`)] : []),
    ]
  }

  const draw = () => swap(body, el('div', '', ...drawn()))

  return {
    /** @param {Parts} parts */
    update({ merges, titles: read }) {
      // The switch itself answers a press whose answer was lost.
      if (merges?.switched?.at !== now?.switched?.at) note = ''
      now = merges
      if (read !== null) titles = read?.titles ?? []
      draw()
    },
  }
}
