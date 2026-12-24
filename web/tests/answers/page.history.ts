import type { Past } from '../../answers.js'

export const past: Past = {
  entries: [
    { place: '2026-05-04T07:40:00Z/3', day: '2026-05-04', at: '2026-05-04T07:40:00Z', kind: 'merged', pr: 'https://github.com/acme/site/pull/12' },
    { place: '2026-05-04T07:30:00Z/2', day: '2026-05-04', at: '2026-05-04T07:30:00Z', kind: 'asked', n: 4, text: 'Put the new basket on the site?', ended: { how: 'approved' } },
    { place: '2026-05-04/1', day: '2026-05-04', at: null, kind: 'decided', id: 'P-0002', text: 'Seeds are sold by weight.', replaced_by: null },
  ],
  next: '2026-05-04/1',
  hidden: 1,
}
