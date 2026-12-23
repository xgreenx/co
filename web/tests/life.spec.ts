import { expect, test } from '@playwright/test'
import type { Happened, Member, OpenAsk } from '../answers.js'
import { acts, standings } from '../life.js'
import { sample } from './answers.js'

const SHOP = 'https://github.com/acme/shop/pull/9'
const at = (minute: number) => `2026-05-04T10:0${minute}:00Z`

const ask = (minute: number, from: string, to: string, more: Partial<OpenAsk> = {}): OpenAsk => {
  return { id: `M-${minute}`, since: at(minute), from, to, read: null, review: false, state: 'waiting', task: null, ...more }
}

/** Break: let an open ask outrank work, take the first ask for the last, or let a parked one hold its member. */
test('a member is at work, waits for the last it asked, or rests', () => {
  const { tasks } = sample()['page.tasks']
  const [task] = tasks
  const row = { ...task.rows[0], owners: ['dev-1', 'dev-2', 'dev-3'] }
  const all = { tasks: [{ ...task, id: 'T-0004', rows: [row] }], unread: 0 }
  const member = (name: string, state: Member['state'], role = 'developer'): Member => ({ name, role, state, since: at(0) })
  const members = [member('dev-1', 'working'), member('dev-2', 'idle'), member('dev-3', 'idle'), member('rev-1', 'down', 'reviewer')]
  const asks = [
    ask(1, 'dev-1', 'rev-1'),
    ask(2, 'dev-2', 'dev-1'),
    ask(3, 'dev-2', 'rev-1', { task: 'T-0001' }),
    ask(1, 'dev-2', 'dev-1'),
    ask(1, 'dev-3', 'rev-1', { state: 'parked' }),
  ]
  expect(standings({ members }, all, { asks, messages: [], more: false })).toEqual([
    { name: 'dev-1', role: 'developer', state: 'work', task: 'T-0004', to: null },
    { name: 'dev-2', role: 'developer', state: 'wait', task: 'T-0001', to: 'rev-1' },
    { name: 'dev-3', role: 'developer', state: 'rest', task: 'T-0004', to: null },
    { name: 'rev-1', role: 'reviewer', state: 'rest', task: null, to: null },
  ])
})

/** Break: send the one who assigns instead of the one assigned, or fly for a session without a name. */
test('who takes, links, judges or is given a task flies to it', () => {
  const event = { at: at(1), task: 'T-0001', by: 'dev-1' }
  const flies = (happened: Happened) => acts([happened], []).flatMap((act) => (act.act === 'fly' ? [act.who] : []))
  expect(flies({ ...event, kind: 'taken', row: 'Map' })).toEqual(['dev-1'])
  expect(flies({ ...event, kind: 'linked', pr: SHOP })).toEqual(['dev-1'])
  expect(flies({ ...event, kind: 'judged', pr: null, decision: 'approve' })).toEqual(['dev-1'])
  expect(flies({ ...event, kind: 'assigned', to: 'dev-2' })).toEqual(['dev-2'])
  expect(flies({ ...event, by: null, kind: 'taken', row: null })).toEqual([])
  expect(flies({ ...event, kind: 'stepped', step: 'execution' })).toEqual([])
})

/** Break: show changes asked for as a yes, draw a moon for a verdict without a pull request, leave messages last, or
 * let an event's id depend on its place in the answer. */
test('tasks, pull requests and messages change in the order they happened', () => {
  const event = { task: 'T-0001', by: null }
  const events: Happened[] = [
    { ...event, at: at(1), kind: 'created' },
    { ...event, at: at(2), kind: 'moved', to: 'now' },
    { ...event, at: at(4), kind: 'judged', pr: SHOP, decision: 'changes' },
    { ...event, at: at(5), kind: 'judged', pr: null, decision: 'approve' },
    { ...event, at: at(6), kind: 'settled', pr: SHOP, state: 'merged' },
  ]
  const messages = [{ id: 'M-1', at: at(3), from: 'dev-1', to: ['rev-1'], kind: 'ask' as const, re: null, task: null }]
  const shown = acts(events, messages)
  expect(shown).toMatchObject([
    { at: at(1), act: 'planet', task: 'T-0001', what: 'born' },
    { at: at(2), act: 'planet', task: 'T-0001', what: 'moved', orbit: 'now' },
    { at: at(3), act: 'say', from: 'dev-1', to: ['rev-1'], what: 'ask', task: null },
    { at: at(4), act: 'moon', task: 'T-0001', pr: SHOP, what: 'returned' },
    { at: at(6), act: 'moon', task: 'T-0001', pr: SHOP, what: 'merged' },
  ])
  const ids = shown.map((act) => act.id)
  expect(new Set(ids).size).toBe(ids.length)
  expect(acts(events.slice(3), []).map((act) => act.id)).toEqual(ids.slice(-1))
})

/** Break: send a blocker for a role to the owner, or give the light the planet's id. */
test('a blocker for the owner sends a light to the owner', () => {
  const blocked = (to: string): Happened => ({ at: at(1), task: 'T-0001', by: 'dev-1', kind: 'blocked', to })
  const shown = acts([blocked('owner')], [])
  expect(shown).toMatchObject([
    { act: 'planet', task: 'T-0001', what: 'blocked' },
    { act: 'say', from: 'dev-1', to: [null], what: 'ask' },
  ])
  expect(shown[0].id).not.toBe(shown[1].id)
  expect(acts([blocked('team-lead')], [])).toMatchObject([{ act: 'planet', what: 'blocked' }])
})

/** Break: leave the member out of the id, or the number of an equal event. */
test('events of one second are told apart, the same way in every answer', () => {
  const event = { at: at(1), task: 'T-0001', kind: 'judged', pr: SHOP, decision: 'approve' } as const
  const taken = { at: at(1), task: 'T-0001', by: 'dev-1', kind: 'taken', row: null } as const
  const ids = (events: Happened[]) => acts(events, []).map(({ id }) => id)
  const both = ids([{ ...event, by: 'rev-1' }, { ...event, by: 'rev-2' }])
  expect(new Set(both).size).toBe(4)
  expect(ids([{ ...event, by: 'rev-2' }])).toEqual(both.slice(2))
  const twice = ids([taken, taken])
  expect(new Set(twice).size).toBe(2)
  expect(ids([taken, taken])).toEqual(twice)
})
