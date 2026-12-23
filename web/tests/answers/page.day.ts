import type { Day } from '../../answers.js'

const by = 'dev-1'
const pr = (number: number) => `https://github.com/acme/shop/pull/${number}`

export const day: Day = {
  events: [
    { at: '2026-05-04T07:00:00+00:00', task: 'T-0001', by, kind: 'linked', pr: pr(7) },
    { at: '2026-05-04T07:10:00+00:00', task: 'T-0002', by, kind: 'created' },
    { at: '2026-05-04T07:15:00+00:00', task: 'T-0002', by: null, kind: 'moved', to: 'next' },
    { at: '2026-05-04T07:20:00+00:00', task: 'T-0001', by, kind: 'settled', pr: pr(7), state: 'merged' },
    { at: '2026-05-04T07:30:00+00:00', task: 'T-0003', by, kind: 'blocked', to: 'owner' },
    { at: '2026-05-04T07:40:00+00:00', task: 'T-0009', by, kind: 'taken', row: 'Map' },
  ],
  titles: { 'T-0001': 'Garden shop', 'T-0002': 'Bus times', 'T-0009': 'Town map' },
  next: null,
  unread: 0,
}
