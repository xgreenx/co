// A made-up company's members.

import type { Members } from '../../answers.js'

export const members: Members = {
  members: [
    { name: 'dev-1', role: 'developer', state: 'working', since: '2026-05-04T10:00:00Z' },
    { name: 'dev-2', role: 'developer', state: 'idle', since: '2026-05-04T09:00:00Z' },
    { name: 'dev-3', role: null, state: 'off', since: null },
    { name: 'rev-1', role: 'reviewer', state: 'headless', since: null },
  ],
}
