// The machine that Docker runs in: whether it is on, who holds it until when, and the owner's own hold of it.

import { el, moment } from './dom.js'
import { nameOf } from './named.js'

/** @import { DockerAsked, DockerHold, DockerMachine, DockerWish, Refused } from './answers.js' */

/** @param {DockerMachine} machine */
function head({ power, on_since }) {
  const since = on_since ? `, since ${moment(on_since)}` : ''
  return { unknown: 'Nobody knows whether Docker is on', off: 'Docker is off', starting: 'Docker starts', on: `Docker is on${since}`, stopping: 'Docker goes off' }[power]
}

/** @param {DockerHold} hold */
const holder = ({ by, because, until }) =>
  el('li', '', el('strong', '', by ? (by.name ? nameOf(by.name) : 'A member') : 'You'), `${by?.task ? ` for ${by.task}` : ''}, until ${moment(until)}${because ? `: ${because}` : ''}`)

/** What a wish of the owner changes: the end of their own hold, or why the last wish came to nothing. @param {DockerMachine} machine */
const own = ({ holds, refused }) => JSON.stringify([holds.find(({ by }) => !by)?.until, refused])

/**
 * @param {(wish: DockerWish['wish']) => Promise<DockerAsked | Refused>} press
 * @param {(id: string, words: string, act: () => void, off: boolean) => HTMLElement} button
 * @param {() => void} draw
 */
export function docker(press, button, draw) {
  let busy = false
  let note = ''
  /** What stood at a press that got no answer; once it changes, the press was heard. @type {string | undefined} */
  let unheard
  /** @type {DockerMachine | undefined} */
  let seen

  /** @param {DockerWish['wish']} wish */
  async function send(wish) {
    busy = true
    note = ''
    unheard = undefined
    const stood = seen && own(seen)
    draw()
    try {
      const answer = await press(wish)
      if ('refused' in answer) note = `Nothing changed: ${answer.refused}`
    } catch {
      note = 'No answer came. Whether it was heard shows here soon.'
      unheard = stood
    }
    busy = false
    draw()
  }

  /** @param {DockerMachine} machine */
  return (machine) => {
    if (unheard !== undefined && unheard !== own(machine)) {
      note = ''
      unheard = undefined
    }
    seen = machine
    const { power, holds, off_at, refused, cores, memory_gib, minutes } = machine
    const mine = holds.some(({ by }) => !by)
    const words = mine ? `Hold it ${minutes} minutes from now` : power === 'off' ? `Start it for ${minutes} minutes` : `Hold it for ${minutes} minutes`
    return [
      el('h2', '', head(machine)),
      el('p', 'quiet', `It runs in a machine of its own with ${cores} cores and ${memory_gib} GB of memory, and only while somebody holds it. Then its containers are stopped and it goes off; nothing in it is deleted.`),
      ...(holds.length ? [el('ul', '', ...holds.map(holder))] : []),
      ...(off_at ? [el('p', '', `Nobody holds it: it goes off at ${moment(off_at)}.`)] : []),
      ...(refused ? [el('p', 'late', `Your last wish came to nothing: ${refused}`)] : []),
      el(
        'p',
        'buttons',
        button('docker-hold', words, () => void send('hold'), busy || power === 'starting'),
        ...(mine ? [button('docker-done', 'I need it no more', () => void send('done'), busy)] : []),
      ),
      ...(note ? [el('p', 'late', note)] : []),
    ]
  }
}
