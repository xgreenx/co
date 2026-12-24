// A made-up task's deployment on the third of four steps, and the one before it.

import type { Deploys } from '../../answers.js'

export const deploys: Deploys = {
  deploys: [
    {
      run: 'https://github.com/acme/site/actions/runs/12',
      name: 'The site',
      started: '2026-05-04T08:00:00Z',
      stands: { kind: 'goes' },
      ends: '2026-05-04T08:21:00Z',
      of: 4,
      steps: [
        {
          name: 'Build',
          stands: { kind: 'ended', how: 'success' },
          started: '2026-05-04T08:00:10Z',
          ended: '2026-05-04T08:06:40Z',
          ends: null,
        },
        {
          name: 'Try it',
          stands: { kind: 'ended', how: 'success' },
          started: '2026-05-04T08:07:00Z',
          ended: '2026-05-04T08:12:00Z',
          ends: null,
        },
        {
          name: 'Roll out',
          stands: { kind: 'goes' },
          started: '2026-05-04T08:14:00Z',
          ended: null,
          ends: '2026-05-04T08:19:00Z',
        },
      ],
    },
    {
      run: 'https://github.com/acme/site/actions/runs/11',
      name: 'The site',
      started: '2026-05-03T16:00:00Z',
      stands: { kind: 'ended', how: 'failure', at: '2026-05-03T16:09:00Z' },
      ends: null,
      of: null,
      steps: [],
    },
  ],
}
