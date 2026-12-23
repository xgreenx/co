// What a made-up company's members ask and answer each other.

import type { Traffic } from '../../answers.js'

export const traffic: Traffic = {
  asks: [
    { id: 'M-000012', since: '2026-05-04T10:12:00Z', from: 'dev-1', to: 'rev-1', read: null, review: true, state: 'waiting', task: 'T-0001' },
    { id: 'M-000014', since: '2026-05-04T10:15:00Z', from: 'dev-2', to: 'dev-1', read: '2026-05-04T10:16:00Z', review: false, state: 'waiting', task: 'T-0004' },
    { id: 'M-000003', since: '2026-05-02T10:00:00Z', from: 'rev-1', to: 'dev-2', read: null, review: false, state: 'old', task: null },
  ],
  messages: [
    { id: 'M-000011', at: '2026-05-04T10:11:00Z', from: 'rev-1', to: ['dev-2'], kind: 'answer', re: null, task: null },
    { id: 'M-000012', at: '2026-05-04T10:12:00Z', from: 'dev-1', to: ['rev-1'], kind: 'ask', re: null, task: 'T-0001' },
    { id: 'M-000013', at: '2026-05-04T10:13:00Z', from: 'rev-1', to: ['dev-1'], kind: 'answer', re: null, task: 'T-0001' },
    { id: 'M-000014', at: '2026-05-04T10:15:00Z', from: 'dev-2', to: ['dev-1'], kind: 'ask', re: null, task: 'T-0004' },
  ],
  more: false,
}
