// Who works with whom: the members in a ring, a line for each ask that waits, a faint one where two wrote.

import { called, el, moment, style } from '../dom.js'
import { doing } from '../doing.js'
import { nameOf } from '../named.js'
import { line, send } from './lines.js'
import { links, ties } from './links.js'
import { load, order, seats } from './seats.js'
import { svg } from '../svg.js'

/** @import { Parts } from '../answers.js' */
/** @import { Ball } from './lines.js' */
/** @import { Links } from './links.js' */

// The style comes with the script: the ring is never drawn without it.
await style('ring/ring.css')

/** The most lights sent at once. */
const MOST_SENT = 12

/** @type {(count: number, one: string, many: string) => string} */
const some = (count, one, many) => `${count} ${count === 1 ? one : many}`

/** @type {(kind: string, head: string, words: string) => HTMLElement} */
const key = (kind, head, words) => el('li', kind, el('i', ''), el('span', '', el('b', '', head), words))

/**
 * @param {HTMLElement} place
 * @param {(task: string) => void} open
 */
export function ring(place, open) {
  /** @type {Parts} */
  let parts = {}
  /** @type {Links | null} */
  let shown = null
  /** What is drawn, as text: the same is not drawn twice. */
  let drawn = ''
  /** @type {string[]} */
  let seated = []
  /** The messages known, none before the first answer. @type {Set<string> | undefined} */
  let known
  /** @type {string | undefined} */
  let pressed
  /** @type {string | undefined} */
  let under
  /** @type {Map<string, HTMLButtonElement>} */
  const buttons = new Map()
  /** Each line with the two it joins. @type {{ group: SVGGElement, ends: string[], pair: boolean }[]} */
  let lines = []

  const picture = svg('svg', { 'aria-hidden': 'true' })
  const owner = el('div', 'owner')
  const people = el('div', 'people')
  const circle = el('div', 'circle', picture, owner, people)
  const legend = el('ul', 'legend')
  const told = el('div', 'told')
  told.ariaLive = 'polite'
  const side = el('aside', '', legend, told)
  const none = el('p', 'none quiet')
  place.append(circle, side, none)

  /** @param {string} name */
  function button(name) {
    const made = el('button', 'seat', el('i', 'ball'), el('span', '', nameOf(name)))
    made.type = 'button'
    made.addEventListener('click', () => {
      pressed = pressed === name ? undefined : name
      point()
    })
    made.addEventListener('pointerenter', (event) => {
      if (event.pointerType !== 'mouse') return
      under = name
      point()
    })
    made.addEventListener('pointerleave', () => {
      if (under !== name) return
      under = undefined
      point()
    })
    return made
  }

  /** What one member waits for and owes. @type {(name: string, links: Links) => HTMLElement[]} */
  function tell(name, { members, asks, pairs, onOwner }) {
    /** @type {(words: string, task: string | null) => HTMLElement} */
    const entry = (words, task) => {
      const about = parts.tasks?.tasks.find(({ id }) => id === task)
      if (!about) return el('li', '', words)
      const go = el('button', 'about', called(about))
      go.type = 'button'
      go.addEventListener('click', () => open(about.id))
      return el('li', '', `${words}: `, go)
    }
    const all = [
      ...(onOwner.includes(name) ? [entry('waits for you', null)] : []),
      ...asks.filter(({ from }) => from === name).map(({ to, since, review, task }) =>
        entry(`waits for ${review ? `a review by ${nameOf(to)}` : nameOf(to)} since ${moment(since)}`, task)),
      ...asks.filter(({ to }) => to === name).map(({ from, since, review, task }) =>
        entry(`owes ${nameOf(from)} ${review ? 'a review' : 'an answer'} since ${moment(since)}`, task)),
      ...pairs.filter(({ one, other }) => one === name || other === name).map(({ one, other, times }) =>
        entry(`${some(times, 'message', 'messages')} with ${nameOf(one === name ? other : one)}`, null)),
    ]
    const role = members.find((member) => member.name === name)?.role ?? ''
    return [
      el('h3', '', nameOf(name), ...(role ? [el('small', 'quiet', ` ${nameOf(role)}`)] : [])),
      doing(name, parts),
      all.length ? el('ul', '', ...all) : el('p', 'quiet', 'Nothing with anybody now'),
    ]
  }

  /** Brings out the member pressed or under the pointer; no line is drawn for it. */
  function point() {
    const name = under ?? pressed
    const near = new Set([name])
    for (const { group, ends } of lines) {
      const its = !!name && ends.includes(name)
      group.classList.toggle('its', its)
      if (its) ends.forEach((end) => near.add(end))
    }
    circle.classList.toggle('one', !!name)
    for (const [one, seat] of buttons) {
      seat.classList.toggle('its', near.has(one))
      seat.ariaPressed = `${pressed === one}`
    }
    // What still holds stays in place, and the keyboard's place in it.
    const next = el('div', '', ...(name && shown ? tell(name, shown) : []))
    if (next.innerHTML !== told.innerHTML) told.replaceChildren(...next.childNodes)
  }

  /** @param {Links} links */
  function draw(links) {
    const tied = ties(links)
    const names = links.members.map(({ name }) => name)
    // Whoever sits stays there as long as nobody comes or goes.
    if (seated.length !== names.length || !seated.every((name) => names.includes(name))) seated = order(names, tied)
    const width = circle.clientWidth
    for (const [name, seat] of buttons) {
      if (names.includes(name)) continue
      seat.remove()
      buttons.delete(name)
      if (pressed === name) pressed = undefined
      if (under === name) under = undefined
    }
    for (const [i, name] of seated.entries()) {
      const seat = buttons.get(name) ?? button(name)
      buttons.set(name, seat)
      if (people.children[i] !== seat) people.insertBefore(seat, people.children[i] ?? null)
    }
    const widest = Math.max(0, ...[...buttons.values()].map((seat) => seat.lastElementChild?.scrollWidth ?? 0))
    const { places, owner: head, height, largest, room } = seats(seated.length, width, innerHeight - 150, widest)
    people.style.setProperty('--room', `${room}px`)
    circle.style.height = `${height}px`
    picture.setAttribute('viewBox', `0 0 ${width} ${height}`)
    const middle = { x: width / 2, y: height / 2 }
    /** @type {Map<string, Ball>} */
    const balls = new Map()
    for (const [i, name] of seated.entries()) {
      const { x, y, right } = places[i]
      const waits = links.asks.filter(({ from, to }) => from === name || to === name).length + (links.onOwner.includes(name) ? 1 : 0)
      const r = waits ? Math.min(largest, 8 + 2.2 * Math.sqrt(waits)) : 6
      balls.set(name, { x, y, r })
      const seat = buttons.get(name)
      if (!seat) continue
      const member = links.members.find((one) => one.name === name)
      seat.classList.toggle('left', !right)
      seat.classList.toggle('still', !member?.working && !waits && !load(tied.get(name)))
      seat.classList.toggle('calm', !waits)
      seat.classList.toggle('held', links.onOwner.includes(name))
      seat.style.setProperty('--r', `${r}px`)
      seat.style.top = `${y}px`
      seat.style.left = right ? `${x}px` : ''
      seat.style.right = right ? '' : `${width - x}px`
    }

    const top = { ...head, r: 44 }
    owner.style.left = `${head.x}px`
    owner.style.top = `${head.y}px`
    owner.classList.toggle('free', !links.things)
    owner.replaceChildren(el('b', '', parts.waits ? `${links.things}` : '?'), 'You')

    lines = []
    /** @type {(from: string, to: string | null, look: Parameters<typeof line>[3]) => void} */
    const join = (from, to, look) => {
      const [start, end] = [balls.get(from), to === null ? top : balls.get(to)]
      if (!start || !end || start === end) return
      lines.push({ group: line(start, end, middle, look), ends: to === null ? [from] : [from, to], pair: to !== null })
    }
    // One line for two members: what waits between them, else that they wrote.
    /** @type {Map<string, { from: string, to: string, times: number, back: boolean, question: boolean }>} */
    const waiting = new Map()
    for (const { from, to, review } of links.asks) {
      const id = JSON.stringify([from, to].sort())
      const one = waiting.get(id) ?? { from, to, times: 0, back: false, question: false }
      one.times++
      one.back ||= from !== one.from
      one.question ||= !review
      waiting.set(id, one)
    }
    for (const { one, other, times } of links.pairs) {
      if (!waiting.has(JSON.stringify([one, other]))) join(one, other, { kind: 'wrote', width: Math.min(3, 0.8 + times * 0.25) })
    }
    for (const { from, to, times, back, question } of waiting.values()) {
      join(from, to, { kind: question ? 'asks' : 'review', width: Math.min(3.2, 1.2 + times * 0.4), arrow: true, back })
    }
    for (const name of links.onOwner) join(name, null, { kind: 'you', width: 1.8, arrow: true })
    picture.replaceChildren(...lines.map(({ group }) => group))

    const reviews = links.asks.filter(({ review }) => review).length
    const questions = links.asks.length - reviews
    legend.replaceChildren(
      ...(parts.waits ? [key('you', some(links.things, 'thing waits on you', 'things wait on you'), some(links.onOwner.length, 'member waits for your answer', 'members wait for your answer'))] : []),
      key('asks', some(questions, 'question waits', 'questions wait'), 'from who asked to who owes the answer'),
      key('review', some(reviews, 'review waits', 'reviews wait'), 'from the author to the reviewer'),
      key('wrote', `${links.more ? 'More than ' : ''}${some(links.written, 'message', 'messages')}`, `sent since ${moment(parts.traffic?.since ?? '')}`),
      ...(links.resting ? [el('li', 'quiet', `${some(links.resting, 'older or parked question is', 'older or parked questions are')} not drawn`)] : []),
    )
    point()
  }

  function show() {
    const width = circle.clientWidth
    if (!shown || !width) return
    const now = JSON.stringify([width, innerHeight, shown, parts.traffic?.since, !!parts.waits])
    if (now === drawn) return
    drawn = now
    draw(shown)
  }

  new ResizeObserver(show).observe(circle)

  return {
    /** @param {Parts} next */
    update(next) {
      parts = next
      shown = links(parts)
      circle.hidden = side.hidden = !shown
      none.textContent = shown
        ? ''
        : parts.members === null
          ? 'The members have no answer now.'
          : parts.traffic === null
            ? 'The messages have no answer now.'
            : ''
      if (!shown) {
        // No name that may no longer be shown stays in the page.
        for (const holder of [picture, owner, people, legend, told]) holder.replaceChildren()
        buttons.clear()
        lines = []
        seated = []
        drawn = ''
        known = pressed = under = undefined
        return
      }
      show()
      point()
      const messages = parts.traffic?.messages ?? []
      const fresh = known ? messages.filter(({ id }) => !known?.has(id)) : []
      known = new Set(messages.map(({ id }) => id))
      if (!circle.clientWidth) return
      for (const { from, to } of fresh.slice(-MOST_SENT)) {
        for (const name of to) {
          const way = lines.find(({ ends, pair }) => pair && ends.includes(from) && ends.includes(name))
          if (way) send(way.group, way.ends[0] !== from)
        }
      }
    },
  }
}
