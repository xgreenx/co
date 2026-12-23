// A made-up company's tasks.

import type { Tasks } from '../../answers.js'

export const tasks: Tasks = [
  {
    id: 'T-0001',
    title: 'Garden shop',
    goal: 'Customers can order seeds for a day they choose.',
    orbit: 'now',
    placed: '2026-05-01T08:00:00Z',
    step: 'execution',
    filled: { done: 18, all: 25 },
    rows: [
      { id: 'Calendar', owners: ['dev-1'] },
      { id: 'Basket', owners: ['dev-2', 'rev-1'] },
    ],
    prs: [{ owner: 'acme', repo: 'site', number: 12, move: 'merge' }],
    decisions: [
      { id: 'P-0002', at: '2026-05-04T09:00:00Z', text: 'Seeds are sold by weight.' },
      { id: 'P-0001', at: '2026-05-02T09:00:00Z', text: 'The shop opens in one country first.' },
    ],
  },
  {
    id: 'T-0002',
    title: 'Bus times',
    goal: 'Each stop shows the next three buses.',
    orbit: 'now',
    placed: '2026-05-02T08:00:00Z',
    step: 'execution',
    filled: { done: 9, all: 20 },
    rows: [{ id: 'Stops', owners: ['rev-1'] }],
    prs: [{ owner: 'acme', repo: 'app', number: 7, move: 'reviewers' }],
    decisions: [],
  },
  {
    id: 'T-0003',
    title: 'Recipe book',
    goal: 'Families keep their recipes in one place.',
    orbit: 'next',
    placed: '2026-05-03T08:00:00Z',
    step: 'execution',
    filled: { done: 8, all: 8 },
    rows: [],
    prs: [],
    decisions: [],
  },
  {
    id: 'T-0004',
    title: 'Old maps',
    goal: "The town's old maps can be seen online.",
    orbit: 'later',
    placed: '2026-05-04T08:00:00Z',
    step: 'execution',
    filled: { done: 3, all: 6 },
    rows: [{ id: 'Scans', owners: [] }],
    prs: [],
    decisions: [],
  },
  {
    id: 'T-0005',
    title: 'Choir plan',
    step: 'discovery',
    rows: [],
    prs: [],
    decisions: [],
  },
]
