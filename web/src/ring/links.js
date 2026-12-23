// Who works with whom, from the page's answers.

import { waiting } from '../../waiting.js'

/** @import { OpenAsk, Parts } from '../../answers.js' */

/** How often two members wrote to each other. @typedef {{ one: string, other: string, times: number }} Pair */

/**
 * @typedef {object} Links
 * @property {{ name: string, role: string, working: boolean }[]} members
 * @property {OpenAsk[]} asks those that wait in a queue
 * @property {number} resting asks that are parked or old
 * @property {Pair[]} pairs
 * @property {number} written
 * @property {boolean} more whether more was written than is counted
 * @property {string[]} onOwner the members who wait for the owner
 * @property {number} things how many things wait on the owner
 */

/** The members a question to the owner holds up. @param {Parts} parts */
function onOwner({ waits, tasks }) {
  const held = waiting(waits).flatMap(({ details }) =>
    (details?.holds ?? []).flatMap((hold) => {
      if ('member' in hold) return [hold.member]
      if (!('row' in hold)) return []
      const task = tasks?.tasks.find(({ id }) => id === hold.row.task)
      return task?.rows.find(({ id }) => id === hold.row.row)?.owners ?? []
    }),
  )
  return [...new Set(held)].sort()
}

/**
 * @param {Parts} parts
 * @returns {Links | null} none until the members and the messages have both answered
 */
export function links(parts) {
  const { members, traffic, waits } = parts
  if (!members || !traffic) return null
  const asks = traffic.asks.filter(({ state }) => state === 'waiting')
  /** @type {Map<string, Pair>} */
  const pairs = new Map()
  for (const { from, to } of traffic.messages) {
    for (const name of to) {
      if (name === from) continue
      const [one, other] = [from, name].sort()
      const key = JSON.stringify([one, other])
      const pair = pairs.get(key) ?? { one, other, times: 0 }
      pair.times++
      pairs.set(key, pair)
    }
  }
  const held = onOwner(parts)
  const known = new Map(members.members.map(({ name, role, state }) => [name, { name, role: role ?? '', working: state === 'working' }]))
  const linked = [...asks.flatMap(({ from, to }) => [from, to]), ...[...pairs.values()].flatMap(({ one, other }) => [one, other]), ...held]
  for (const name of linked) if (!known.has(name)) known.set(name, { name, role: '', working: false })
  return {
    members: [...known.values()],
    asks,
    resting: traffic.asks.length - asks.length,
    pairs: [...pairs.values()],
    written: traffic.messages.length,
    more: traffic.more,
    onOwner: held,
    things: waiting(waits).length + (waits?.hidden ?? 0),
  }
}

/**
 * How much each member has to do with each other one: a message counts once, an open ask twice.
 * @param {Links} links
 */
export function ties({ asks, pairs }) {
  /** @type {Map<string, Map<string, number>>} */
  const ties = new Map()
  /** @type {(from: string, to: string, by: number) => void} */
  const add = (from, to, by) => {
    const row = ties.get(from) ?? new Map()
    row.set(to, (row.get(to) ?? 0) + by)
    ties.set(from, row)
  }
  for (const { one, other, times } of pairs) {
    add(one, other, times)
    add(other, one, times)
  }
  for (const { from, to } of asks) {
    if (from === to) continue
    add(from, to, 2)
    add(to, from, 2)
  }
  return ties
}
